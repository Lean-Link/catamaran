//! Copying, moving and deleting whole folders over FTP, as jobs like the ones on disks: name
//! clashes are asked, progress is told, and a lost connection is taken up again where it broke.

use super::list::Item;
use super::{pause, Client, Done, Fail, Session};
use crate::file_ops::{self, check_part, modified_ms, Answer, Conflict, Decision, ErrorKind, Job, OpError, Overwrite};
use crate::oplog::Kind;
use serde::Deserialize;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// An item on the server, as the panel knows it.
#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Remote {
    pub path: String,
    pub is_dir: bool,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub modified: Option<i64>,
}

impl Remote {
    pub(crate) fn name(&self) -> &str {
        self.path.trim_end_matches('/').rsplit('/').next().unwrap_or("")
    }

    pub(crate) fn child(&self, item: Item) -> Self {
        Self { path: join(&self.path, &item.name), is_dir: item.is_dir, size: item.size, modified: item.modified }
    }
}

pub fn join(dir: &str, name: &str) -> String {
    format!("{}/{name}", dir.trim_end_matches('/'))
}

/// A server's name as a file name here: characters Windows can't have become `_`.
pub(crate) fn local_name(name: &str) -> Result<String, String> {
    let clean: String = name.chars().map(|c| if matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*' | '\\' | '/') || c.is_control() { '_' } else { c }).collect();
    let clean = if cfg!(windows) { clean.trim_end_matches(['.', ' ']).to_string() } else { clean };
    check_part(&clean).map(|()| clean)
}

/// The session while a job runs: folders are copied and deleted with everything in them, also what
/// the panel doesn't show.
struct All<'a>(&'a mut Session, bool);

impl<'a> All<'a> {
    fn of(s: &'a mut Session) -> Self {
        let was = s.server.hidden;
        s.show_hidden(true);
        Self(s, was)
    }
}

impl std::ops::Deref for All<'_> {
    type Target = Session;
    fn deref(&self) -> &Session {
        self.0
    }
}

impl std::ops::DerefMut for All<'_> {
    fn deref_mut(&mut self) -> &mut Session {
        self.0
    }
}

impl Drop for All<'_> {
    fn drop(&mut self) {
        self.0.show_hidden(self.1);
    }
}

fn note(job: &mut Job, what: &str, e: Fail) {
    match e {
        Fail::Cancelled => job.summary.cancelled = true,
        e => job.summary.note(format!("{what}: {}", OpError::from(e).message)),
    }
}

/// Errors that end the whole job rather than one item.
fn fatal(e: &Fail) -> bool {
    matches!(e, Fail::Lost(_) | Fail::Login(_) | Fail::Certificate { .. })
}

/// Tries `work` again after a lost connection, as often as Options say.
fn persist<T>(s: &mut Session, job: &mut Job, mut work: impl FnMut(&mut Client, &mut Job) -> Done<T>) -> Done<T> {
    let cancel = job.cancel_flag();
    let mut attempt = 1;
    loop {
        if job.cancelled() {
            return Err(Fail::Cancelled);
        }
        if s.client.as_ref().is_none_or(|c| c.ctl.is_none()) {
            s.client = None;
        }
        let result = match &mut s.client {
            Some(c) => work(c, job),
            None => Client::connect(&s.server).and_then(|c| work(s.client.insert(c), job)),
        };
        match result {
            Err(Fail::Lost(_)) if attempt < s.server.retries.max(1) => {
                attempt += 1;
                pause(s.server.delay, cancel)?;
            }
            other => return other,
        }
    }
}

// ---------- From the server ----------

/// Copies `items` into the folder `dest`; `name` renames a single one. With `take` what was
/// copied completely is deleted on the server.
pub fn download(s: &mut Session, items: &[Remote], dest: &Path, name: Option<&str>, take: bool, job: &mut Job) -> Result<(), OpError> {
    fs::create_dir_all(dest).map_err(|e| OpError::io(dest, &e))?;
    let s = &mut *All::of(s);
    for item in items {
        let whole = if job.cancelled() {
            false
        } else {
            match name.map_or_else(|| local_name(item.name()), |n| check_part(n).map(|()| n.to_string())) {
                Ok(name) => fetch(s, item, &dest.join(name), take, job).map_err(OpError::from)?,
                Err(why) => {
                    job.summary.note(format!("{}: {why}", item.path));
                    false
                }
            }
        };
        if !whole {
            job.summary.incomplete.push(item.path.clone());
        }
    }
    Ok(())
}

/// Copies one item; true when all of it came.
fn fetch(s: &mut Session, item: &Remote, target: &Path, take: bool, job: &mut Job) -> Done<bool> {
    if job.cancelled() {
        return Ok(false);
    }
    if item.is_dir {
        return fetch_folder(s, item, target, take, job);
    }
    let Decision::Write(target) = job.resolve(&item.path, item.size, item.modified, target) else { return Ok(false) };
    let mut part = target.file_name().unwrap_or_default().to_os_string();
    part.push(".catamaran.part");
    let part = target.with_file_name(part);
    let result = fetch_file(s, item, &part, job).and_then(|bytes| {
        let place = || {
            if let Some(ms) = item.modified {
                let _ = File::options().write(true).open(&part)?.set_modified(moment(ms));
            }
            file_ops::make_writable(&target);
            fs::rename(&part, &target)
        };
        place().map_err(|e| Fail::Local(OpError::io(&target, &e)))?;
        Ok(bytes)
    });
    match result {
        Ok(bytes) => {
            job.summary.files += 1;
            job.summary.bytes += bytes;
            job.log(Kind::Copy, || format!("{} -> {}", item.path, target.display()));
            if take {
                if let Err(e) = persist(s, job, |c, _| c.delete_file(&item.path)) {
                    note(job, &item.path, e);
                    return Ok(false);
                }
            }
            Ok(true)
        }
        Err(e) => {
            let _ = fs::remove_file(&part);
            if fatal(&e) {
                return Err(e);
            }
            note(job, &item.path, e);
            Ok(false)
        }
    }
}

fn fetch_folder(s: &mut Session, item: &Remote, target: &Path, take: bool, job: &mut Job) -> Done<bool> {
    let cancel = job.cancel_flag();
    let children = match persist(s, job, |c, _| c.list(&item.path, cancel)) {
        Ok(children) => children,
        Err(e) if fatal(&e) => return Err(e),
        Err(e) => {
            note(job, &item.path, e);
            return Ok(false);
        }
    };
    if !target.is_dir() {
        if let Err(e) = fs::create_dir_all(target) {
            job.summary.fail(target, &e);
            return Ok(false);
        }
        job.summary.dirs += 1;
    }
    let mut whole = true;
    for child in children {
        let child = item.child(child);
        whole &= match local_name(child.name()) {
            Ok(name) => fetch(s, &child, &target.join(name), take, job)?,
            Err(why) => {
                job.summary.note(format!("{}: {why}", child.path));
                false
            }
        };
        if job.cancelled() {
            return Ok(false);
        }
    }
    if take && whole {
        if let Err(e) = persist(s, job, |c, _| c.delete_folder(&item.path)) {
            note(job, &item.path, e);
            return Ok(false);
        }
    }
    Ok(whole)
}

/// Gets the file into `part`; after a lost connection only what is still missing.
fn fetch_file(s: &mut Session, item: &Remote, part: &Path, job: &mut Job) -> Done<u64> {
    let local = |e: std::io::Error| Fail::Local(OpError::io(part, &e));
    let text = s.server.is_text(item.name());
    let mut out = File::create(part).map_err(local)?;
    let mut have = 0u64;
    let before = job.summary.bytes;
    let shown = Path::new(&item.path).to_path_buf();
    let mut no_rest = false;
    let result = persist(s, job, |c, job| {
        c.mode(text)?;
        if have > 0 && (text || no_rest) {
            have = 0; // text changes its length on the way
        }
        out.set_len(have).map_err(local)?;
        out.seek(SeekFrom::Start(have)).map_err(local)?;
        let cancel = job.cancel_flag();
        let start = have;
        let done = c.receive(&format!("RETR {}", item.path), start, cancel, &mut |bytes| {
            out.write_all(bytes).map_err(local)?;
            have += bytes.len() as u64;
            job.summary.bytes = before + have;
            job.tick(&shown);
            Ok(())
        });
        match done {
            // It can't go on in the middle: from the start then.
            Err(Fail::Refused { code: 500..=504, .. }) if start > 0 => {
                no_rest = true;
                Err(Fail::Lost("the server can't resume".into()))
            }
            other => other,
        }
    });
    job.summary.bytes = before;
    result.map(|()| have)
}

pub(crate) fn moment(ms: i64) -> SystemTime {
    let d = Duration::from_millis(ms.unsigned_abs());
    if ms < 0 { UNIX_EPOCH - d } else { UNIX_EPOCH + d }
}

/// Copies one file to a temp folder for F3 and Enter; returns where it is.
pub fn temp_copy(s: &mut Session, item: &Remote, cancel: &AtomicBool, report: &mut dyn FnMut(&file_ops::Progress)) -> Result<String, OpError> {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    (&s.server.host, s.server.port, &s.server.user, &item.path).hash(&mut hasher);
    let dir = crate::archive::temp_root().join(format!("ftp-{:016x}", hasher.finish()));
    let name = local_name(item.name()).map_err(|e| OpError::new(ErrorKind::InvalidName, e))?;
    let mut ask = |_: &Conflict| Answer::Cancel;
    let mut job = Job::new(Overwrite::Replace, cancel, report, &mut ask);
    download(s, std::slice::from_ref(item), &dir, Some(&name), false, &mut job)?;
    if job.summary.cancelled {
        return Err(OpError::new(ErrorKind::Other, "Cancelled"));
    }
    match job.summary.errors.pop() {
        Some(e) => Err(OpError::new(ErrorKind::Other, e)),
        None => Ok(dir.join(name).display().to_string()),
    }
}

// ---------- To the server ----------

/// What is already in the folders written to: path -> its items.
type Known = HashMap<String, HashMap<String, Item>>;

/// Copies the files and folders `sources` into the server's folder `dir`; `name` renames a
/// single one. With `take` what was copied completely is deleted here.
pub fn upload(s: &mut Session, sources: &[String], dir: &str, name: Option<&str>, take: bool, job: &mut Job) -> Result<(), OpError> {
    let mut known = Known::new();
    let s = &mut *All::of(s);
    for source in sources {
        let path = Path::new(source);
        let own = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let whole = !job.cancelled() && send(s, path, dir, name.unwrap_or(&own), take, &mut known, job).map_err(OpError::from)?;
        if !whole {
            job.summary.incomplete.push(source.clone());
        }
    }
    Ok(())
}

fn inside<'a>(s: &mut Session, dir: &str, known: &'a mut Known, job: &mut Job) -> Done<&'a mut HashMap<String, Item>> {
    if !known.contains_key(dir) {
        let cancel = job.cancel_flag();
        let items = persist(s, job, |c, _| c.list(dir, cancel))?;
        known.insert(dir.to_string(), items.into_iter().map(|i| (i.name.clone(), i)).collect());
    }
    Ok(known.get_mut(dir).expect("just put there"))
}

fn send(s: &mut Session, source: &Path, dir: &str, name: &str, take: bool, known: &mut Known, job: &mut Job) -> Done<bool> {
    if job.cancelled() {
        return Ok(false);
    }
    let meta = match fs::symlink_metadata(source) {
        Ok(m) => m,
        Err(e) => {
            job.summary.fail(source, &e);
            return Ok(false);
        }
    };
    if meta.is_symlink() {
        job.summary.skipped += 1; // links aren't followed, as when copying on a disk
        return Ok(false);
    }
    let there = inside(s, dir, known, job)?;
    if meta.is_dir() {
        let target = join(dir, name);
        match there.get(name) {
            Some(i) if i.is_dir || i.link => {}
            Some(_) => {
                job.summary.note(format!("{target}: a file with this name already exists"));
                return Ok(false);
            }
            None => {
                let mut tried = false;
                let made = persist(s, job, |c, _| match c.make_folder(&target) {
                    Err(Fail::Refused { .. }) if tried => Ok(()), // made before the connection broke
                    other => {
                        tried = true;
                        other
                    }
                });
                if let Err(e) = made {
                    if fatal(&e) {
                        return Err(e);
                    }
                    note(job, &target, e);
                    return Ok(false);
                }
                job.summary.dirs += 1;
                known.insert(target.clone(), HashMap::new());
            }
        }
        let mut children: Vec<_> = match fs::read_dir(source).and_then(|d| d.collect::<Result<_, _>>()) {
            Ok(c) => c,
            Err(e) => {
                job.summary.fail(source, &e);
                return Ok(false);
            }
        };
        children.sort_by_key(|c| c.file_name());
        let mut whole = true;
        for child in children {
            whole &= send(s, &child.path(), &target, &child.file_name().to_string_lossy(), take, known, job)?;
            if job.cancelled() {
                return Ok(false);
            }
        }
        if take && whole {
            if let Err(e) = fs::remove_dir(source) {
                job.summary.fail(source, &e);
                return Ok(false);
            }
        }
        return Ok(whole);
    }
    let modified = modified_ms(&meta);
    let Some(name) = place(&source.display().to_string(), meta.len(), modified, dir, name, there, job) else { return Ok(false) };
    let target = join(dir, &name);
    match send_file(s, source, &target, job) {
        Ok(bytes) => {
            job.summary.files += 1;
            job.summary.bytes += bytes;
            job.log(Kind::Copy, || format!("{} -> {target}", source.display()));
            if let Some(ms) = modified {
                let _ = s.run(job.cancel_flag(), |c| c.set_modified(&target, ms));
            }
            if take {
                file_ops::make_writable(source);
                if let Err(e) = fs::remove_file(source) {
                    job.summary.fail(source, &e);
                    return Ok(false);
                }
            }
            Ok(true)
        }
        Err(e) if fatal(&e) => Err(e),
        Err(e) => {
            note(job, &target, e);
            Ok(false)
        }
    }
}

/// The clash question for a file on the server (`Job::resolve` looks at files here).
pub(crate) fn place(source: &str, size: u64, modified: Option<i64>, dir: &str, name: &str, there: &mut HashMap<String, Item>, job: &mut Job) -> Option<String> {
    let mut name = name.to_string();
    loop {
        let Some(old) = there.get(&name) else { break };
        let target = join(dir, &name);
        if old.is_dir {
            job.summary.note(format!("{target}: a folder with this name already exists"));
            return None;
        }
        let older = old.modified.unwrap_or(i64::MIN) < modified.unwrap_or(i64::MIN);
        let answer = match job.policy() {
            Overwrite::Replace => Answer::Overwrite,
            Overwrite::Older if older => Answer::Overwrite,
            Overwrite::Older | Overwrite::Skip => Answer::Skip,
            Overwrite::Rename => Answer::Rename { name: free_there(&name, there) },
            Overwrite::Ask => job.ask_about(&Conflict {
                source: source.to_string(),
                target,
                source_size: size,
                source_modified: modified,
                target_size: old.size,
                target_modified: old.modified,
                protected: None,
                kept: false, // on a server: nothing is kept
            }),
        };
        match answer {
            Answer::Overwrite => break,
            Answer::OverwriteAll => {
                job.set_policy(Overwrite::Replace);
                break;
            }
            Answer::OverwriteOlderAll => job.set_policy(Overwrite::Older),
            Answer::SkipAll => job.set_policy(Overwrite::Skip),
            Answer::Skip => {
                job.summary.skipped += 1;
                return None;
            }
            Answer::Rename { name: new } => match check_part(new.trim()) {
                Ok(()) => name = new.trim().to_string(),
                Err(why) => {
                    job.summary.note(format!("{source}: {why}"));
                    return None;
                }
            },
            Answer::Cancel => {
                job.cancel_flag().store(true, std::sync::atomic::Ordering::SeqCst);
                job.summary.cancelled = true;
                return None;
            }
        }
    }
    there.insert(name.clone(), Item { name: name.clone(), is_dir: false, link: false, size, modified });
    Some(name)
}

/// `name (2).ext`, the first that isn't there.
fn free_there(name: &str, there: &HashMap<String, Item>) -> String {
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => name.split_at(i),
        _ => (name, ""),
    };
    (2..).map(|n| format!("{stem} ({n}){ext}")).find(|n| !there.contains_key(n)).expect("endless")
}

/// Sends the file; after a lost connection it goes on after what the server has.
fn send_file(s: &mut Session, source: &Path, target: &str, job: &mut Job) -> Done<u64> {
    let local = |e: std::io::Error| Fail::Local(OpError::io(source, &e));
    let text = s.server.is_text(target.rsplit('/').next().unwrap_or(""));
    let mut from = File::open(source).map_err(local)?;
    let before = job.summary.bytes;
    let (mut first, mut no_rest) = (true, false);
    let mut sent = 0u64;
    let result = persist(s, job, |c, job| {
        let mut start = 0;
        if !first && !text && !no_rest {
            start = c.size(target).unwrap_or(0).min(sent);
        }
        first = false;
        c.mode(text)?;
        from.seek(SeekFrom::Start(start)).map_err(local)?;
        sent = start;
        let cancel = job.cancel_flag();
        let mut lines = CrLf::default();
        let done = c.store(&format!("STOR {target}"), start, cancel, &mut |buf| {
            // Room for the line ends that text gets.
            let half = buf.len() / 2;
            let n = from.read(if text { &mut buf[..half] } else { &mut *buf }).map_err(local)?;
            sent += n as u64;
            job.summary.bytes = before + sent;
            job.tick(source);
            Ok(if text { lines.fix(buf, n) } else { n })
        });
        match done {
            Err(Fail::Refused { code: 500..=504, .. }) if start > 0 => {
                no_rest = true;
                Err(Fail::Lost("the server can't resume".into()))
            }
            other => other,
        }
    });
    job.summary.bytes = before;
    result.map(|()| sent)
}

/// Text goes over the network with CR LF at the end of its lines.
#[derive(Default)]
struct CrLf {
    after_cr: bool,
}

impl CrLf {
    /// Puts the missing CRs into the first `n` bytes of `buf`, which has room for twice as many.
    fn fix(&mut self, buf: &mut [u8], n: usize) -> usize {
        let text = buf[..n].to_vec();
        let mut at = 0;
        for b in text {
            if b == b'\n' && !self.after_cr {
                buf[at] = b'\r';
                at += 1;
            }
            self.after_cr = b == b'\r';
            buf[at] = b;
            at += 1;
        }
        at
    }
}

// ---------- On the server ----------

/// Deletes files, and folders with everything in them.
pub fn delete(s: &mut Session, items: &[Remote], job: &mut Job) -> Result<(), OpError> {
    let s = &mut *All::of(s);
    for item in items {
        if job.cancelled() || !remove(s, item, job).map_err(OpError::from)? {
            job.summary.incomplete.push(item.path.clone());
        }
    }
    Ok(())
}

fn remove(s: &mut Session, item: &Remote, job: &mut Job) -> Done<bool> {
    let cancel = job.cancel_flag();
    job.tick(Path::new(&item.path));
    let result = if item.is_dir {
        persist(s, job, |c, _| c.list(&item.path, cancel)).and_then(|children| {
            let mut whole = true;
            for child in children {
                whole &= remove(s, &item.child(child), job)?;
                if job.cancelled() {
                    return Ok(false);
                }
            }
            if whole {
                persist(s, job, |c, _| c.delete_folder(&item.path))?;
                job.summary.dirs += 1;
            }
            Ok(whole)
        })
    } else {
        persist(s, job, |c, _| c.delete_file(&item.path)).map(|()| {
            job.summary.files += 1;
            true
        })
    };
    match result {
        Ok(whole) => {
            if whole {
                job.log(Kind::Delete, || format!("FTP: {}", item.path));
            }
            Ok(whole)
        }
        Err(e) if fatal(&e) => Err(e),
        Err(e) => {
            note(job, &item.path, e);
            Ok(false)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_from_a_server_stay_inside_the_folder() {
        assert_eq!(local_name("a:b?.txt").unwrap(), "a_b_.txt");
        assert_eq!(local_name("..\\x").unwrap(), ".._x");
        for bad in ["..", ".", ""] {
            assert!(local_name(bad).is_err(), "{bad}");
        }
        // Windows drops dots and spaces at a name's end, which leaves nothing of this one.
        assert_eq!(local_name("...").is_err(), cfg!(windows));
    }

    #[test]
    fn text_gets_its_line_ends() {
        let mut lines = CrLf::default();
        let mut buf = *b"a\nb\r--------";
        let n = lines.fix(&mut buf, 4);
        assert_eq!(&buf[..n], b"a\r\nb\r");
        let mut buf = *b"\nc\n---";
        let n = lines.fix(&mut buf, 3);
        assert_eq!(&buf[..n], b"\nc\r\n"); // the CR came in the piece before
    }
}
