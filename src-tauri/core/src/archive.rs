//! Archives as folders (the original's "treat archives like directories"): list what's inside,
//! extract items with F5, and extract a single file to a temp folder to open or view it.
//! Files > Pack (Alt+F5) makes a new archive from files and folders; Files > Unpack (Alt+F9)
//! extracts whole ones; Files > Test Archive(s) checks them. F5 into an archive panel adds to it
//! and F8 inside one deletes from it: both rewrite the archive, copying the other entries as they are.
//!
//! Zip and 7z are read and written, also with a password and in pieces; RAR is read only. Each
//! format is a module that lists its `Item`s and hands out the wanted ones as readers; everything
//! else here is the same for all of them.

mod rarfile;
mod sevenzip;
pub(crate) mod times;
pub mod volumes;
pub(crate) use times::{civil_date, wall_ms};
mod zipraw;

use crate::plugins;
use crate::file_ops::{self, Answer, Conflict, Decision, ErrorKind, Job, OpError, Overwrite, Progress, Summary};
use crate::fs_ops::{self, Entry};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, BufReader, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::AtomicBool;
use volumes::Volumes;
use zip::ZipArchive;
use zipraw::{Pick, RawZip};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveListing {
    pub entries: Vec<Entry>,
    /// Some file in it is encrypted.
    pub encrypted: bool,
    /// Why nothing can be added to it or deleted from it; null when it can be changed.
    pub fixed: Option<&'static str>,
}

/// How to pack.
#[derive(Clone, Default)]
pub struct Options {
    /// 0 (store) to 9 (smallest); 6 for zip and 5 for 7z when not given.
    pub level: Option<i64>,
    /// For the files packed (AES-256), and for reading an archive that is changed.
    pub password: Option<String>,
    /// Cut the archive into files of this many bytes.
    pub volume: Option<u64>,
    /// 7z: pack files together, which makes smaller archives.
    pub solid: bool,
    /// 7z: with a password, hide the names of the files too.
    pub encrypt_names: bool,
}

/// The smallest piece of a split archive.
pub const MIN_VOLUME: u64 = 64 << 10;

/// One entry of an archive: `a/b/c`, folders with or without a `/` at the end.
pub(crate) struct Item {
    pub(crate) name: String,
    pub(crate) is_dir: bool,
    pub(crate) size: u64,
    /// Local wall-clock time, see times.rs.
    pub(crate) modified: Option<i64>,
    pub(crate) encrypted: bool,
}

/// Takes the wanted entries, in the order the format has them: the index and its data, or why it
/// can't be read. False stops.
pub(crate) type Each<'a> = &'a mut dyn FnMut(usize, Result<&mut dyn Read, String>) -> bool;

pub(crate) fn password_error(archive: &Path, given: bool) -> OpError {
    let what = if given { "wrong password (or the archive is damaged)" } else { "the files in it are protected with a password" };
    OpError::new(ErrorKind::Password, format!("{}: {what}", archive.display()))
}

fn other(message: impl Into<String>) -> OpError {
    OpError::new(ErrorKind::Other, message)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Format {
    Zip,
    SevenZ,
    Rar,
    /// Whatever a packer plugin reads (plugins/packer.rs).
    Plugin,
}

/// By the first bytes; a file that isn't there or is something else counts as a zip, whose
/// reader then says what is wrong.
fn format_of(archive: &Path) -> Format {
    let mut head = [0; 6];
    let _ = File::open(archive).and_then(|mut f| f.read_exact(&mut head));
    match &head {
        b"7z\xBC\xAF\x27\x1C" => Format::SevenZ,
        b"Rar!\x1A\x07" => Format::Rar,
        _ if archive.extension().is_some_and(|e| e.eq_ignore_ascii_case("rar")) => Format::Rar,
        _ if plugins::packer_for(archive).is_some() => Format::Plugin,
        _ => Format::Zip,
    }
}

/// Why `archive` can't be changed.
fn fixed(archive: &Path) -> Option<&'static str> {
    if format_of(archive) == Format::Rar {
        Some("RAR archives can only be read")
    } else if format_of(archive) == Format::Plugin {
        Some("archives of a plugin can be read and created, but not changed")
    } else if volumes::pieces(archive).len() > 1 {
        Some("this archive is split into several files, which can only be read")
    } else {
        None
    }
}

fn changeable(archive: &Path) -> Result<Format, OpError> {
    match fixed(archive) {
        Some(why) => Err(other(format!("{}: {why}", archive.display()))),
        None => Ok(format_of(archive)),
    }
}

/// An open archive of any format.
enum Source {
    Zip { zip: ZipArchive<BufReader<Volumes>>, items: Vec<Item>, password: Option<String> },
    SevenZ(Box<sevenzip::SevenZ>),
    Rar(Box<rarfile::Rar>),
    Plugin(Box<plugins::packer::Packed>),
}

fn open_zip(archive: &Path) -> Result<ZipArchive<BufReader<Volumes>>, OpError> {
    let paths = volumes::pieces(archive);
    let no = |e: io::Error| match e.kind() {
        io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof => other(format!("{}: {e}", archive.display())),
        _ => OpError::io(archive, &e),
    };
    let whole = if paths.len() > 1 { RawZip::open(&paths).map_err(no)?.joined() } else { Volumes::open(&paths).map_err(no)? };
    ZipArchive::new(BufReader::new(whole)).map_err(|e| other(format!("{}: not a readable zip file ({e})", archive.display())))
}

impl Source {
    fn open(archive: &Path, password: Option<&str>) -> Result<Self, OpError> {
        Ok(match format_of(archive) {
            Format::SevenZ => Self::SevenZ(Box::new(sevenzip::SevenZ::open(archive, password)?)),
            Format::Rar => Self::Rar(Box::new(rarfile::Rar::open(archive, password)?)),
            Format::Plugin => {
                let plugin = plugins::packer_for(archive).ok_or_else(|| other("The plugin was switched off"))?;
                Self::Plugin(Box::new(plugins::packer::Packed::open(archive, &plugin)?))
            }
            Format::Zip => {
                let mut zip = open_zip(archive)?;
                let items = (0..zip.len())
                    .map(|i| {
                        let f = zip.by_index_raw(i).map_err(|e| other(format!("{}: {e}", archive.display())))?;
                        Ok(Item {
                            name: f.name().replace('\\', "/").trim_start_matches('/').to_string(),
                            is_dir: f.is_dir(),
                            size: f.size(),
                            modified: f.last_modified().map(times::naive_ms),
                            encrypted: f.encrypted(),
                        })
                    })
                    .collect::<Result<_, OpError>>()?;
                Self::Zip { zip, items, password: password.filter(|p| !p.is_empty()).map(str::to_string) }
            }
        })
    }

    fn items(&self) -> &[Item] {
        match self {
            Self::Zip { items, .. } => items,
            Self::SevenZ(a) => &a.items,
            Self::Rar(a) => &a.items,
            Self::Plugin(a) => &a.items,
        }
    }

    /// Reads the wanted entries. An error of kind Password says that one is needed or that it is
    /// wrong; then nothing usable came out.
    fn read(&mut self, archive: &Path, wanted: &[bool], each: Each) -> Result<(), OpError> {
        let (zip, items, password) = match self {
            Self::SevenZ(a) => return a.read(archive, wanted, each),
            Self::Rar(a) => return a.read(archive, wanted, each),
            Self::Plugin(a) => return a.read(archive, wanted, each),
            Self::Zip { zip, items, password } => (zip, items, password.as_deref()),
        };
        if password.is_none() && items.iter().zip(wanted).any(|(it, &w)| w && it.encrypted) {
            return Err(password_error(archive, false));
        }
        let mut worked = false; // the password opened a file
        for i in (0..items.len()).filter(|&i| wanted[i]) {
            let encrypted = items[i].encrypted;
            let file = match password.filter(|_| encrypted) {
                Some(p) => zip.by_index_decrypt(i, p.as_bytes()),
                None => zip.by_index(i),
            };
            let on = match file {
                Ok(mut f) => {
                    let mut watched = Watched { inner: &mut f, failed: false };
                    let on = each(i, Ok(&mut watched));
                    // The old zip encryption lets one wrong password in 256 through.
                    if encrypted && watched.failed && !worked {
                        return Err(password_error(archive, true));
                    }
                    worked |= encrypted && !watched.failed;
                    on
                }
                Err(zip::result::ZipError::InvalidPassword) if !worked => return Err(password_error(archive, true)),
                Err(e) => each(i, Err(e.to_string())),
            };
            if !on {
                break;
            }
        }
        Ok(())
    }
}

/// Whether a file of this name opens like a folder (the window has the same rule: archives.js).
pub fn is_archive_name(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    [".zip", ".7z", ".rar", ".zip.001", ".7z.001"].iter().any(|end| name.ends_with(end)) || plugins::packer_for(Path::new(&name)).is_some()
}

/// An entry of an archive as Search sees it.
pub struct Inside<'a> {
    /// Path in the archive, with `/`.
    pub name: &'a str,
    pub is_dir: bool,
    pub size: u64,
    /// Milliseconds since 1970 (UTC), as for files on a disk.
    pub modified: Option<i64>,
}

/// For Search: hands the entries that `pick` chooses to `each`. With `read` each file comes with
/// its contents, or with None when it can't be read. `each` returns false to stop.
pub fn look_inside(
    archive: &Path,
    read: bool,
    pick: &dyn Fn(&Inside) -> bool,
    each: &mut dyn FnMut(&Inside, Option<&mut dyn Read>) -> bool,
) -> Result<(), OpError> {
    let mut source = Source::open(archive, None)?;
    let own: Vec<(String, bool, u64, Option<i64>)> = source
        .items()
        .iter()
        .map(|it| {
            let utc = it.modified.and_then(|wall| times::from_wall_ms(wall).duration_since(std::time::UNIX_EPOCH).ok());
            (it.name.trim_end_matches('/').to_string(), it.is_dir, it.size, utc.map(|d| d.as_millis() as i64))
        })
        .collect();
    let inside = |i: usize| Inside { name: &own[i].0, is_dir: own[i].1, size: own[i].2, modified: own[i].3 };
    let wanted: Vec<bool> = (0..own.len()).map(|i| pick(&inside(i))).collect();
    if read {
        return source.read(archive, &wanted, &mut |i, data| each(&inside(i), data.ok()));
    }
    for i in (0..own.len()).filter(|&i| wanted[i]) {
        if !each(&inside(i), None) {
            break;
        }
    }
    Ok(())
}

/// Notes whether a read failed.
pub(crate) struct Watched<'a> {
    inner: &'a mut dyn Read,
    failed: bool,
}

impl Read for Watched<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let got = self.inner.read(buf);
        self.failed |= got.is_err();
        got
    }
}

/// `\a\b\` -> `a/b`.
fn normalize_inner(inner: &str) -> String {
    inner.replace('\\', "/").trim_matches('/').to_string()
}

/// An entry name as a safe relative path, or None if it tries to leave the target folder
/// (`../x`, `/x`, `C:x`): the classic "zip slip".
fn safe_relative(name: &str) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for part in name.split('/').filter(|p| !p.is_empty()) {
        if part == "." || part == ".." || part.contains(':') {
            return None;
        }
        let path = Path::new(part);
        if !matches!(path.components().next(), Some(Component::Normal(_))) || path.components().count() != 1 {
            return None;
        }
        out.push(part);
    }
    (!out.as_os_str().is_empty()).then_some(out)
}

pub fn read_archive(archive: &Path, inner: &str, sort: fs_ops::SortSpec, password: Option<&str>) -> Result<ArchiveListing, OpError> {
    let inner = normalize_inner(inner);
    let prefix = if inner.is_empty() { String::new() } else { format!("{inner}/") };
    let source = Source::open(archive, password)?;
    // name -> (is_dir, size, modified)
    let mut children: BTreeMap<&str, (bool, u64, Option<i64>)> = BTreeMap::new();
    let mut found = inner.is_empty();
    for item in source.items() {
        if safe_relative(&item.name).is_none() {
            continue; // never show entries that point outside the archive
        }
        let name = item.name.trim_end_matches('/');
        if name == inner {
            found |= item.is_dir;
            continue; // the folder's own entry
        }
        let Some(rest) = name.strip_prefix(&prefix) else { continue };
        found = true;
        match rest.split_once('/') {
            // Something inside a sub-folder.
            Some((child, _)) => children.entry(child).or_insert((true, 0, None)).0 = true,
            None => {
                children.insert(rest, (item.is_dir, item.size, item.modified));
            }
        }
    }
    if !found {
        return Err(OpError::new(ErrorKind::NotFound, format!("{inner} isn't in {}", archive.display())));
    }
    let mut entries: Vec<Entry> = children
        .into_iter()
        .map(|(name, (is_dir, size, modified))| fs_ops::archive_entry(name, is_dir, size, modified))
        .collect();
    fs_ops::sort_entries(&mut entries, sort);
    Ok(ArchiveListing { entries, encrypted: source.items().iter().any(|i| i.encrypted), fixed: fixed(archive) })
}

/// Which of the asked-for items each entry belongs to: the length of the part of its name that
/// stays behind (extracting `a/docs` gives `docs/…`), or None. The second list is the items that
/// aren't there.
fn picked(items: &[Item], asked: &[String]) -> (Vec<Option<usize>>, Vec<String>) {
    let asked: Vec<String> = asked.iter().map(|i| normalize_inner(i)).filter(|i| !i.is_empty()).collect();
    let set: HashSet<&str> = asked.iter().map(String::as_str).collect();
    let mut seen: HashSet<&str> = HashSet::new();
    let bases = items
        .iter()
        .map(|item| {
            let name = item.name.trim_end_matches('/');
            let ends = name.match_indices('/').map(|(i, _)| i).chain([name.len()]);
            let whole = ends.map(|e| &name[..e]).find(|part| set.contains(part))?;
            seen.insert(set.get(whole)?);
            Some(whole.rfind('/').map_or(0, |i| i + 1))
        })
        .collect();
    let gone = asked.iter().filter(|a| !seen.contains(a.as_str())).cloned().collect();
    (bases, gone)
}

pub fn extract_items(archive: &Path, items: &[String], dest_dir: &Path, password: Option<&str>, job: &mut Job) -> Result<(), OpError> {
    if !fs::metadata(dest_dir).map(|m| m.is_dir()).unwrap_or(false) {
        return Err(OpError::new(ErrorKind::NotFound, format!("{} is not a folder", dest_dir.display())));
    }
    let mut source = Source::open(archive, password)?;
    let (bases, gone) = picked(source.items(), items);
    extract(&mut source, archive, &bases, dest_dir, job)?;
    for item in gone {
        job.summary.note(format!("{item}: not found in {}", archive.display()));
    }
    Ok(())
}

pub fn unpack_all(archive: &Path, dest_dir: &Path, password: Option<&str>, job: &mut Job) -> Result<(), OpError> {
    if !fs::metadata(dest_dir).map(|m| m.is_dir()).unwrap_or(false) {
        return Err(OpError::new(ErrorKind::NotFound, format!("{} is not a folder", dest_dir.display())));
    }
    let mut source = Source::open(archive, password)?;
    let bases = vec![Some(0); source.items().len()];
    extract(&mut source, archive, &bases, dest_dir, job)
}

/// Writes the entries with a base (see `picked`) below `dest_dir`.
fn extract(source: &mut Source, archive: &Path, bases: &[Option<usize>], dest_dir: &Path, job: &mut Job) -> Result<(), OpError> {
    let mut wanted = vec![false; bases.len()];
    let mut folders = Vec::new();
    // What the entries are, apart from `source`, which is busy while it reads.
    let mut plan: HashMap<usize, (PathBuf, String, u64, Option<i64>)> = HashMap::new();
    for (i, item) in source.items().iter().enumerate() {
        let Some(base) = bases[i] else { continue };
        let Some(rel) = safe_relative(&item.name).and_then(|_| safe_relative(&item.name[base..])) else {
            job.summary.note(format!("{}: points outside the target folder, not extracted", item.name));
            continue;
        };
        if item.is_dir {
            folders.push(dest_dir.join(rel));
        } else {
            wanted[i] = true;
            plan.insert(i, (dest_dir.join(rel), item.name.clone(), item.size, item.modified));
        }
    }
    let mut made_folders = false;
    source.read(archive, &wanted, &mut |i, data| {
        if !made_folders {
            made_folders = true;
            make_folders(&folders, job);
        }
        if job.cancelled() {
            return false;
        }
        let (target, name, size, modified) = &plan[&i];
        let data = match data {
            Ok(d) => d,
            Err(e) => {
                job.summary.note(format!("{name}: {e}"));
                return true;
            }
        };
        if let Some(parent) = target.parent() {
            if let Err(e) = job.journal.make_dirs(parent) {
                job.summary.fail(parent, &e);
                return true;
            }
        }
        let from = format!("{}\\{}", archive.display(), name.replace('/', "\\"));
        if let Decision::Write(t) = job.resolve(&from, *size, *modified, target) {
            job.tick(&t);
            // A file that is replaced goes to the journal's holding folder first.
            let replaced = job.journal.before_write(&t);
            match write_file(data, &t, *modified, job) {
                Ok(Some(bytes)) => {
                    job.journal.created(&t, replaced);
                    job.summary.files += 1;
                    job.summary.bytes += bytes;
                }
                Ok(None) => {
                    job.journal.put_back(&t, replaced);
                    return false;
                }
                Err(e) => {
                    job.journal.put_back(&t, replaced);
                    job.summary.fail(&t, &e);
                }
            }
        }
        !job.cancelled()
    })?;
    if !made_folders && !job.cancelled() {
        make_folders(&folders, job); // there were no files at all
    }
    Ok(())
}

fn make_folders(folders: &[PathBuf], job: &mut Job) {
    for f in folders.iter().filter(|f| !f.is_dir()) {
        match job.journal.make_dirs(f) {
            Ok(()) => job.summary.dirs += 1,
            Err(e) => job.summary.fail(f, &e),
        }
    }
}

/// Writes `data` to `target` with its date, under another name until it is complete: a damaged,
/// wrongly decrypted or cancelled file never replaces a good one. None when cancelled.
fn write_file(data: &mut dyn Read, target: &Path, modified: Option<i64>, job: &mut Job) -> io::Result<Option<u64>> {
    let mut name = target.file_name().unwrap_or_default().to_os_string();
    name.push(".catamaran.part");
    let part = target.with_file_name(name);
    let result = (|| {
        let mut out = File::create(&part)?;
        let mut buf = vec![0; 1 << 16];
        let mut bytes = 0;
        loop {
            let n = match data.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            };
            out.write_all(&buf[..n])?;
            bytes += n as u64;
            if job.cancelled() {
                return Ok(None);
            }
        }
        if let Some(wall) = modified {
            let _ = out.set_modified(times::from_wall_ms(wall));
        }
        drop(out);
        file_ops::make_writable(target);
        fs::rename(&part, target)?;
        Ok(Some(bytes))
    })();
    if !matches!(result, Ok(Some(_))) {
        let _ = fs::remove_file(&part);
    }
    result
}

/// Packing without Tauri, for tests.
pub fn pack_with(sources: &[String], dest: &Path, cancel: &AtomicBool) -> Result<Summary, OpError> {
    let mut report = |_: &Progress| {};
    let mut ask = |_: &Conflict| Answer::Cancel;
    let mut job = Job::new(Overwrite::Replace, cancel, &mut report, &mut ask);
    pack_items(sources, dest, &Options::default(), &mut job)?;
    Ok(job.summary)
}

/// Unpacking without Tauri, for tests: existing files are replaced.
pub fn unpack_with(archive: &Path, dest_dir: &Path, cancel: &AtomicBool) -> Result<Summary, OpError> {
    let mut report = |_: &Progress| {};
    let mut ask = |_: &Conflict| Answer::Cancel;
    let mut job = Job::new(Overwrite::Replace, cancel, &mut report, &mut ask);
    unpack_all(archive, dest_dir, None, &mut job)?;
    Ok(job.summary)
}

/// Packs into a new archive, whose name says the format: `.7z`, anything else is a zip.
/// The journal gets the new archive (and keeps a replaced one, when it keeps files).
pub fn pack_items(sources: &[String], dest: &Path, options: &Options, job: &mut Job) -> Result<(), OpError> {
    if !job.journal.is_on() {
        return pack_new(sources, dest, options, job);
    }
    let replaced = job.journal.before_write(dest);
    let result = pack_new(sources, dest, options, job);
    if result.is_ok() && dest.is_file() {
        job.journal.created(dest, replaced);
    } else {
        job.journal.put_back(dest, replaced);
    }
    result
}

fn pack_new(sources: &[String], dest: &Path, options: &Options, job: &mut Job) -> Result<(), OpError> {
    if sources.is_empty() {
        return Err(other("Nothing to pack"));
    }
    let parent = dest.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    if !parent.is_dir() {
        return Err(OpError::new(ErrorKind::NotFound, format!("{} is not a folder", parent.display())));
    }
    if options.volume.is_some_and(|v| v < MIN_VOLUME) {
        return Err(other(format!("The files of a split archive need at least {} KB each", MIN_VOLUME >> 10)));
    }
    let files = collect(sources, "", &[dest], job);
    if dest.extension().is_some_and(|e| e.eq_ignore_ascii_case("7z")) {
        return sevenzip::create(dest, &files, options, job);
    }
    if let Some(plugin) = plugins::packer_for(dest) {
        return pack_by_plugin(&plugin, dest, sources, &files, job);
    }
    let part = part_name(dest);
    let result = write_new_zip(&part, &files, options, job).and_then(|whole| {
        let Some(limit) = options.volume.filter(|_| whole) else { return Ok(whole) };
        if fs::metadata(&part).map_or(0, |m| m.len()) <= limit {
            return Ok(true);
        }
        let zip = RawZip::open(&[part.clone()]).map_err(|e| OpError::io(dest, &e))?;
        let picks: Vec<Pick> = (0..zip.len()).map(|entry| Pick { source: 0, entry, name: None }).collect();
        zipraw::write(dest, &mut [zip], &picks, Some(limit), &mut |_| !job.cancelled()).map_err(|e| OpError::io(dest, &e))?;
        Ok(false) // the pieces are in place, the whole file goes
    });
    replace_with(&part, dest, result)
}

fn pack_by_plugin(plugin: &plugins::Plugin, dest: &Path, sources: &[String], files: &[SourceFile], job: &mut Job) -> Result<(), OpError> {
    let from = Path::new(&sources[0]).parent().unwrap_or(Path::new(""));
    if sources.iter().any(|s| Path::new(s).parent() != Some(from)) {
        return Err(other("A plugin packs the files of one folder at a time"));
    }
    if !plugin.pack {
        return Err(other("This plugin only reads archives"));
    }
    let names: Vec<String> = files.iter().map(|f| f.name.replace('/', "\\") + if f.meta.is_dir() && !f.name.ends_with('/') { "\\" } else { "" }).collect();
    // Under a name with the right extension: some plugins go by it.
    let part = dest.with_file_name(format!("part-{}-{}", std::process::id(), dest.file_name().unwrap_or_default().to_string_lossy()));
    let result = plugins::packer::create(plugin, &part, from, &names, job);
    let done = matches!(result, Ok(true));
    replace_with(&part, dest, result)?;
    if done {
        for f in files {
            *(if f.meta.is_dir() { &mut job.summary.dirs } else { &mut job.summary.files }) += 1;
            job.summary.bytes += if f.meta.is_dir() { 0 } else { f.meta.len() };
        }
    }
    Ok(())
}

/// `x.zip` -> `x.zip.part`, the name of an archive that isn't complete yet.
pub(crate) fn part_name(dest: &Path) -> PathBuf {
    let mut name = dest.file_name().unwrap_or_default().to_os_string();
    name.push(".part");
    dest.with_file_name(name)
}

/// Puts the finished `part` in the place of `dest` when `result` says true; otherwise removes it,
/// so a cancelled or failed write never leaves half an archive under the real name (and an
/// existing archive being changed stays as it was).
pub(crate) fn replace_with(part: &Path, dest: &Path, result: Result<bool, OpError>) -> Result<(), OpError> {
    match result {
        Ok(true) => {
            for old in volumes::pieces(dest).into_iter().filter(|p| p.is_file()) {
                file_ops::make_writable(&old);
                let _ = fs::remove_file(old);
            }
            fs::rename(part, dest).map_err(|e| {
                let _ = fs::remove_file(part);
                OpError::io(dest, &e)
            })
        }
        done => {
            let _ = fs::remove_file(part);
            done.map(|_| ())
        }
    }
}

/// A file or folder to pack, and its name in the archive.
pub(crate) struct SourceFile {
    path: PathBuf,
    name: String,
    meta: fs::Metadata,
}

/// Everything in `sources`, folders with all that is in them, with names under `prefix` (`""` or
/// `a/b/`). Links aren't followed or packed. `skip` are files that are left out: the archive
/// itself.
fn collect(sources: &[String], prefix: &str, skip: &[&Path], job: &mut Job) -> Vec<SourceFile> {
    let mut out = Vec::new();
    for src in sources {
        if job.cancelled() {
            break;
        }
        let src = Path::new(src);
        let Some(top) = src.file_name().map(|n| format!("{prefix}{}", n.to_string_lossy())) else { continue };
        match fs::metadata(src) {
            Ok(meta) if meta.is_dir() => {}
            Ok(meta) => {
                if !skip.iter().any(|s| same_file(src, s)) {
                    out.push(SourceFile { path: src.to_path_buf(), name: top, meta });
                }
                continue;
            }
            Err(e) => {
                job.summary.fail(src, &e);
                continue;
            }
        }
        for entry in walkdir::WalkDir::new(src).follow_links(false) {
            if job.cancelled() {
                break;
            }
            let entry = match entry {
                Ok(e) => e,
                Err(e) => {
                    job.summary.note(e.to_string());
                    continue;
                }
            };
            let path = entry.path();
            if entry.file_type().is_symlink() {
                job.summary.skipped += 1;
                continue;
            }
            if skip.iter().any(|s| s.file_name() == path.file_name() && same_file(path, s)) {
                continue;
            }
            let mut name = top.clone();
            for part in path.strip_prefix(src).unwrap_or(path).components() {
                name.push('/');
                name.push_str(&part.as_os_str().to_string_lossy());
            }
            match entry.metadata() {
                Ok(meta) => out.push(SourceFile { path: path.to_path_buf(), name, meta }),
                Err(e) => job.summary.note(e.to_string()),
            }
        }
    }
    out
}

/// Packs `files` into a new zip at `path`. False when cancelled.
fn write_new_zip(path: &Path, files: &[SourceFile], options: &Options, job: &mut Job) -> Result<bool, OpError> {
    let out = File::create(path).map_err(|e| OpError::io(path, &e))?;
    let mut zip = zip::ZipWriter::new(io::BufWriter::with_capacity(1 << 18, out));
    let level = options.level.unwrap_or(6).clamp(0, 9);
    let method = if level == 0 { zip::CompressionMethod::Stored } else { zip::CompressionMethod::Deflated };
    let mut base = zip::write::SimpleFileOptions::default()
        .compression_method(method)
        .compression_level(if level == 0 { None } else { Some(level) });
    if let Some(p) = options.password.as_deref().filter(|p| !p.is_empty()) {
        base = base.with_aes_encryption(zip::AesMode::Aes256, p);
    }
    for f in files {
        if job.cancelled() {
            return Ok(false);
        }
        let mut opts = base;
        if let Some(t) = f.meta.modified().ok().and_then(times::zip_time) {
            opts = opts.last_modified_time(t);
        }
        if f.meta.is_dir() {
            match zip.add_directory(format!("{}/", f.name), opts) {
                Ok(()) => job.summary.dirs += 1,
                Err(e) => job.summary.note(format!("{}: {e}", f.path.display())),
            }
            continue;
        }
        job.tick(&f.path);
        // A file that can't be opened is left out; one that fails half-way is taken out again.
        let mut data = match File::open(&f.path) {
            Ok(d) => d,
            Err(e) => {
                job.summary.fail(&f.path, &e);
                continue;
            }
        };
        let packed = zip
            .start_file(&*f.name, opts.large_file(f.meta.len() >= 0xFFFF_FFFF))
            .map_err(io::Error::other)
            .and_then(|()| copy_until(&mut data, &mut zip, job, &f.path));
        match packed {
            Ok(Some(bytes)) => {
                job.summary.files += 1;
                job.summary.bytes += bytes;
            }
            Ok(None) => return Ok(false),
            Err(e) => {
                job.summary.fail(&f.path, &e);
                zip.abort_file().map_err(|e| other(format!("{}: {e}", path.display())))?;
            }
        }
    }
    let end = |e: String| other(format!("{}: {e}", path.display()));
    let out = zip.finish().map_err(|e| end(e.to_string()))?.into_inner().map_err(|e| end(e.to_string()))?;
    out.sync_all().map_err(|e| OpError::io(path, &e))?;
    Ok(true)
}

/// Copies until the end; None when the job is cancelled.
fn copy_until(from: &mut dyn Read, to: &mut dyn Write, job: &mut Job, shown: &Path) -> io::Result<Option<u64>> {
    let mut buf = vec![0; 1 << 16];
    let mut bytes = 0;
    loop {
        let n = match from.read(&mut buf) {
            Ok(0) => return Ok(Some(bytes)),
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        to.write_all(&buf[..n])?;
        bytes += n as u64;
        if job.cancelled() {
            return Ok(None);
        }
        job.tick(shown);
    }
}

/// Whether `name` is `item` or inside the folder `item`.
fn is_under(name: &str, item: &str) -> bool {
    let name = name.trim_end_matches('/');
    name == item || name.strip_prefix(item).is_some_and(|rest| rest.starts_with('/'))
}

/// The names of a zip's entries, in the order of its table of contents. The zip reader decodes
/// them; it leaves out an entry that a later one of the same name replaces.
fn raw_names(archive: &Path, raw: &RawZip) -> Result<Vec<String>, OpError> {
    let mut zip = open_zip(archive)?;
    let mut by_start = HashMap::new();
    for i in 0..zip.len() {
        let f = zip.by_index_raw(i).map_err(|e| other(format!("{}: {e}", archive.display())))?;
        by_start.insert(f.header_start(), f.name().to_string());
    }
    Ok((0..raw.len())
        .map(|i| {
            let name = by_start.get(&raw.start(i)).cloned().unwrap_or_else(|| String::from_utf8_lossy(raw.name(i)).into_owned());
            name.replace('\\', "/").trim_start_matches('/').to_string()
        })
        .collect())
}

fn open_raw(archive: &Path) -> Result<RawZip, OpError> {
    RawZip::open(&volumes::pieces(archive)).map_err(|e| other(format!("{}: {e}", archive.display())))
}

/// Writes the zip `archive` again from `picks`.
fn rewrite_zip(archive: &Path, mut sources: Vec<RawZip>, picks: &[Pick], names: &dyn Fn(&Pick) -> String, job: &mut Job) -> Result<(), OpError> {
    let part = part_name(archive);
    let mut shown = (usize::MAX, PathBuf::new());
    let written = zipraw::write(&part, &mut sources, picks, None, &mut |n| {
        if shown.0 != n {
            shown = (n, PathBuf::from(names(&picks[n])));
        }
        job.tick(&shown.1);
        !job.cancelled()
    });
    drop(sources);
    replace_with(&part, archive, written.map_err(|e| OpError::io(archive, &e)))
}

pub fn delete_entries(archive: &Path, items: &[String], password: Option<&str>, job: &mut Job) -> Result<(), OpError> {
    let items: Vec<String> = items.iter().map(|i| normalize_inner(i)).filter(|i| !i.is_empty()).collect();
    if items.is_empty() {
        return Err(other("Nothing to delete"));
    }
    let keep = |name: &str| !items.iter().any(|it| is_under(name, it));
    let dropped;
    if changeable(archive)? == Format::SevenZ {
        let mut a = sevenzip::SevenZ::open(archive, password)?;
        let kept: Vec<bool> = a.items.iter().map(|i| keep(&i.name)).collect();
        dropped = kept.iter().filter(|k| !**k).count();
        let options = Options { password: password.map(str::to_string), ..Options::default() };
        a.rewrite(archive, &kept, &[], &options, job)?;
    } else {
        let raw = open_raw(archive)?;
        let names = raw_names(archive, &raw)?;
        let picks: Vec<Pick> = (0..raw.len()).filter(|&i| keep(&names[i])).map(|entry| Pick { source: 0, entry, name: None }).collect();
        dropped = raw.len() - picks.len();
        rewrite_zip(archive, vec![raw], &picks, &|p| names[p.entry].clone(), job)?;
    }
    if !job.cancelled() {
        job.summary.files += dropped as u64;
    }
    Ok(())
}

/// `inner` as the start of the names in that folder: `""` or `a/b/`.
fn folder_prefix(inner: &str) -> Result<String, OpError> {
    let inner = normalize_inner(inner);
    if !inner.is_empty() && safe_relative(&inner).is_none() {
        return Err(other(format!("{inner}: not a valid folder inside the archive")));
    }
    Ok(if inner.is_empty() { String::new() } else { format!("{inner}/") })
}

fn same_name(name: &str) -> String {
    name.trim_end_matches('/').to_lowercase()
}

/// Tries the password on the smallest encrypted entry; fine when nothing is encrypted. The
/// window does this before it adds to an archive, so that a wrong one is asked for again.
pub fn unlock(archive: &Path, password: Option<&str>) -> Result<(), OpError> {
    let mut source = Source::open(archive, password)?;
    let smallest = source.items().iter().enumerate().filter(|(_, i)| i.encrypted).min_by_key(|(_, i)| i.size).map(|(i, _)| i);
    let Some(index) = smallest else { return Ok(()) };
    let wanted: Vec<bool> = (0..source.items().len()).map(|i| i == index).collect();
    source.read(archive, &wanted, &mut |_, data| {
        let _ = data.map(|d| io::copy(d, &mut io::sink()));
        true
    })
}

/// Adds files and folders in the folder `inner`; entries of the same name are replaced. With
/// `take`, they are deleted from the disk once they are all in the archive.
pub fn add_entries(archive: &Path, inner: &str, sources: &[String], options: &Options, take: bool, job: &mut Job) -> Result<(), OpError> {
    if sources.is_empty() {
        return Err(other("Nothing to add"));
    }
    let format = changeable(archive)?;
    // One password per archive.
    if options.password.is_some() {
        unlock(archive, options.password.as_deref())?;
    }
    let prefix = folder_prefix(inner)?;
    // The folder the files go into needs no entry of its own: names hold their folders.
    let files = collect(sources, &prefix, &[archive], job);
    let replaced: HashSet<String> = files.iter().map(|f| same_name(&f.name)).collect();
    if format == Format::SevenZ {
        let mut a = sevenzip::SevenZ::open(archive, options.password.as_deref())?;
        let keep: Vec<bool> = a.items.iter().map(|i| !replaced.contains(&same_name(&i.name))).collect();
        a.rewrite(archive, &keep, &files, options, job)?;
    } else {
        let raw = open_raw(archive)?;
        let names = raw_names(archive, &raw)?;
        let mut name = archive.file_name().unwrap_or_default().to_os_string();
        name.push(".new.part");
        let new = archive.with_file_name(name);
        let added = write_new_zip(&new, &files, options, job).and_then(|whole| {
            if !whole {
                return Ok(());
            }
            let fresh = open_raw(&new)?;
            let picks: Vec<Pick> = (0..raw.len())
                .filter(|&i| !replaced.contains(&same_name(&names[i])))
                .map(|entry| Pick { source: 0, entry, name: None })
                .chain((0..fresh.len()).map(|entry| Pick { source: 1, entry, name: None }))
                .collect();
            rewrite_zip(archive, vec![raw, fresh], &picks, &|p| if p.source == 0 { names[p.entry].clone() } else { archive.display().to_string() }, job)
        });
        let _ = fs::remove_file(&new);
        added?;
    }
    if take && !job.cancelled() {
        take_away(&files, job);
    }
    Ok(())
}

/// After packing `files` with "move": deletes exactly those, and only when everything went well.
fn take_away(files: &[SourceFile], job: &mut Job) {
    if job.summary.problems() > 0 {
        return job.summary.note("Not everything could be packed: the originals were kept".into());
    }
    // From the end, so that a folder is empty when its turn comes.
    for f in files.iter().rev() {
        let done = match fs::symlink_metadata(&f.path) {
            Ok(now) if !now.is_dir() && (now.len() != f.meta.len() || now.modified().ok() != f.meta.modified().ok()) => {
                job.summary.note(format!("{}: changed while it was packed, kept", f.path.display()));
                continue;
            }
            Ok(now) if now.is_dir() => fs::remove_dir(&f.path),
            Ok(_) => {
                file_ops::make_writable(&f.path);
                fs::remove_file(&f.path)
            }
            Err(e) => Err(e),
        };
        if let Err(e) = done {
            job.summary.fail(&f.path, &e);
        }
    }
}

/// Packs like [`pack_items`], then deletes the originals ("Move to archive").
pub fn pack_and_take(sources: &[String], dest: &Path, options: &Options, job: &mut Job) -> Result<(), OpError> {
    // The journal must never offer to remove this archive: it is the only copy afterwards. So
    // the archive isn't written down as made, and the originals are written down as gone.
    let replaced = fs::symlink_metadata(dest).is_ok_and(|m| !m.is_dir());
    pack_new(sources, dest, options, job)?;
    if replaced {
        job.journal.lost(dest, "replaced");
    }
    if !job.cancelled() {
        for s in sources {
            job.journal.lost(Path::new(s), "packed");
        }
        // As packed: nothing was added in between, and a change since then is noticed by its date.
        let mut quiet = std::mem::take(&mut job.summary);
        let files = collect(sources, "", &[dest], job);
        std::mem::swap(&mut quiet, &mut job.summary);
        take_away(&files, job);
    }
    Ok(())
}

/// Copies `items` of one archive into the folder `inner` of another. Between zips the entries are
/// copied as they are, also encrypted ones; otherwise through a temporary folder. `password` is
/// for the source, the one in `options` for the target.
pub fn copy_between(from: &Path, items: &[String], password: Option<&str>, to: &Path, inner: &str, options: &Options, job: &mut Job) -> Result<(), OpError> {
    let format = changeable(to)?;
    if same_file(from, to) {
        return Err(OpError::new(ErrorKind::SameFolder, "Source and target are the same archive"));
    }
    let prefix = folder_prefix(inner)?;
    if format == Format::Zip && format_of(from) == Format::Zip {
        let source = open_raw(from)?;
        let target = open_raw(to)?;
        let (names, old) = (raw_names(from, &source)?, raw_names(to, &target)?);
        let list: Vec<Item> = names.iter().map(|n| Item { name: n.clone(), is_dir: n.ends_with('/'), size: 0, modified: None, encrypted: false }).collect();
        let (bases, gone) = picked(&list, items);
        let new: Vec<(usize, String)> = bases
            .iter()
            .enumerate()
            .filter_map(|(i, base)| Some((i, format!("{prefix}{}", &names[i][(*base)?..]))))
            .filter(|(_, name)| safe_relative(name).is_some())
            .collect();
        let replaced: HashSet<String> = new.iter().map(|(_, n)| same_name(n)).collect();
        let picks: Vec<Pick> = (0..old.len())
            .filter(|&i| !replaced.contains(&same_name(&old[i])))
            .map(|entry| Pick { source: 0, entry, name: None })
            .chain(new.iter().map(|(entry, name)| Pick { source: 1, entry: *entry, name: Some(name.clone()) }))
            .collect();
        rewrite_zip(to, vec![target, source], &picks, &|p| p.name.clone().unwrap_or_else(|| old[p.entry].clone()), job)?;
        if !job.cancelled() {
            job.summary.dirs += new.iter().filter(|(_, n)| n.ends_with('/')).count() as u64;
            job.summary.files += new.iter().filter(|(_, n)| !n.ends_with('/')).count() as u64;
        }
        for item in gone {
            job.summary.note(format!("{item}: not found in {}", from.display()));
        }
        return Ok(());
    }
    let temp = temp_root().join(format!("copy-{}-{:x}", std::process::id(), times::wall_ms(std::time::SystemTime::now())));
    fs::create_dir_all(&temp).map_err(|e| OpError::io(&temp, &e))?;
    let copied = extract_items(from, items, &temp, password, job).and_then(|()| {
        if job.cancelled() {
            return Ok(());
        }
        // Counted once: when they are packed.
        (job.summary.files, job.summary.dirs, job.summary.bytes) = (0, 0, 0);
        let tops: Vec<String> = fs::read_dir(&temp).into_iter().flatten().flatten().map(|e| e.path().display().to_string()).collect();
        if tops.is_empty() { Ok(()) } else { add_entries(to, inner, &tops, options, false, job) }
    });
    let _ = fs::remove_dir_all(&temp);
    copied
}

pub fn test_one(archive: &Path, password: Option<&str>, job: &mut Job) -> Result<(), OpError> {
    let mut source = match Source::open(archive, password) {
        Ok(s) => s,
        Err(e) if e.kind == ErrorKind::Password => return Err(e),
        Err(e) => {
            job.summary.note(e.message);
            return Ok(());
        }
    };
    job.summary.dirs += source.items().iter().filter(|i| i.is_dir).count() as u64;
    let labels: Vec<PathBuf> = source.items().iter().map(|i| PathBuf::from(format!("{}\\{}", archive.display(), i.name.replace('/', "\\")))).collect();
    let wanted: Vec<bool> = source.items().iter().map(|i| !i.is_dir).collect();
    // Reading to the end makes the readers compare the checksum.
    source.read(archive, &wanted, &mut |i, data| {
        job.tick(&labels[i]);
        match data.map_err(io::Error::other).and_then(|d| copy_until(d, &mut io::sink(), job, &labels[i])) {
            Ok(Some(bytes)) => {
                job.summary.files += 1;
                job.summary.bytes += bytes;
            }
            Ok(None) => return false,
            Err(e) => job.summary.note(format!("{}: {e}", labels[i].display())),
        }
        !job.cancelled()
    })
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(x), Ok(y)) => x == y,
        _ => false,
    }
}

pub(crate) fn temp_root() -> PathBuf {
    std::env::temp_dir().join("catamaran-archives")
}

pub fn temp_copy(archive: &Path, inner: &str, password: Option<&str>) -> Result<String, OpError> {
    use std::hash::{Hash, Hasher};
    let inner = normalize_inner(inner);
    let rel = safe_relative(&inner).ok_or_else(|| other(format!("{inner}: not a valid name inside the archive")))?;
    let file_name = rel.file_name().ok_or_else(|| other("no file name"))?.to_owned();
    // One folder per archive + entry, so same-named files from different places don't collide.
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    (archive, &inner).hash(&mut hasher);
    let dir = temp_root().join(format!("{:016x}", hasher.finish()));
    fs::create_dir_all(&dir).map_err(|e| OpError::io(&dir, &e))?;

    let mut source = Source::open(archive, password)?;
    let mut wanted: Vec<bool> = source.items().iter().map(|i| !i.is_dir && i.name == inner).collect();
    let index = wanted.iter().rposition(|&w| w).ok_or_else(|| other(format!("{inner} isn't in {}", archive.display())))?;
    wanted.iter_mut().enumerate().for_each(|(i, w)| *w = i == index);
    let modified = source.items()[index].modified;
    let target = dir.join(file_name);
    let cancel = AtomicBool::new(false);
    let (mut report, mut ask) = (|_: &Progress| {}, |_: &Conflict| Answer::Cancel);
    let mut job = Job::new(Overwrite::Replace, &cancel, &mut report, &mut ask);
    let mut result = Err(io::Error::other("it can't be read"));
    source.read(archive, &wanted, &mut |_, data| {
        result = data.map_err(io::Error::other).and_then(|d| write_file(d, &target, modified, &mut job));
        false
    })?;
    result.map_err(|e| other(format!("{inner}: {e}")))?;
    Ok(target.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file_ops::{Answer, Conflict, Progress};
    use std::io::Write;
    use std::sync::atomic::AtomicBool;
    use zip::write::SimpleFileOptions;

    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("catamaran-zip-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("out")).unwrap();
        dir
    }

    /// docs/readme.txt, docs/sub/a.txt, top.txt, empty/ and a malicious ../evil.txt.
    fn sample_zip(dir: &Path) -> PathBuf {
        let path = dir.join("sample.zip");
        let mut w = zip::ZipWriter::new(File::create(&path).unwrap());
        let opts = SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated)
            .last_modified_time(zip::DateTime::from_date_and_time(2024, 3, 5, 14, 30, 0).unwrap());
        for (name, body) in [("docs/readme.txt", "read me"), ("docs/sub/a.txt", "aaa"), ("top.txt", "top"), ("../evil.txt", "x")] {
            w.start_file(name, opts).unwrap();
            w.write_all(body.as_bytes()).unwrap();
        }
        w.add_directory("empty/", opts).unwrap();
        w.finish().unwrap();
        path
    }

    fn names(listing: &ArchiveListing) -> Vec<(String, bool)> {
        listing
            .entries
            .iter()
            .map(|e| {
                let full = if e.ext.is_empty() { e.name.clone() } else { format!("{}.{}", e.name, e.ext) };
                (full, e.is_dir)
            })
            .collect()
    }

    #[test]
    fn lists_folders_and_files_level_by_level() {
        let dir = scratch("list");
        let zip = sample_zip(&dir);
        let top = read_archive(&zip, "", fs_ops::SortSpec::default(), None).unwrap();
        assert_eq!(
            names(&top),
            [("docs".into(), true), ("empty".into(), true), ("top.txt".into(), false)],
            "the ../evil.txt entry is never shown"
        );
        let top_txt = top.entries.iter().find(|e| e.name == "top").unwrap();
        assert_eq!(top_txt.size, 3);
        // 2024-03-05 14:30 as wall-clock time.
        assert_eq!(top_txt.modified, Some(1_709_649_000_000));
        assert_eq!(names(&read_archive(&zip, "docs", fs_ops::SortSpec::default(), None).unwrap()), [("sub".into(), true), ("readme.txt".into(), false)]);
        assert_eq!(names(&read_archive(&zip, "\\docs\\sub\\", fs_ops::SortSpec::default(), None).unwrap()), [("a.txt".into(), false)]);
        assert!(read_archive(&zip, "nope", fs_ops::SortSpec::default(), None).is_err());
        assert!(read_archive(&dir.join("missing.zip"), "", fs_ops::SortSpec::default(), None).is_err());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn extracts_folders_and_files_and_asks_on_clashes() {
        let dir = scratch("extract");
        let zip = sample_zip(&dir);
        let out = dir.join("out");
        fs::write(out.join("top.txt"), "mine").unwrap();
        let cancel = AtomicBool::new(false);
        let mut asked = Vec::new();
        {
            let mut report = |_: &Progress| {};
            let mut ask = |c: &Conflict| {
                asked.push(c.target.clone());
                Answer::Skip
            };
            let mut job = Job::new(Overwrite::Ask, &cancel, &mut report, &mut ask);
            extract_items(&zip, &["docs".into(), "top.txt".into(), "empty".into(), "gone".into()], &out, None, &mut job).unwrap();
            assert_eq!((job.summary.files, job.summary.skipped), (2, 1));
            assert_eq!(job.summary.errors.len(), 1, "{:?}", job.summary.errors); // "gone" isn't there
        }
        assert_eq!(asked.len(), 1);
        assert_eq!(fs::read_to_string(out.join("docs/readme.txt")).unwrap(), "read me");
        assert_eq!(fs::read_to_string(out.join("docs/sub/a.txt")).unwrap(), "aaa");
        assert_eq!(fs::read_to_string(out.join("top.txt")).unwrap(), "mine");
        assert!(out.join("empty").is_dir());
        assert!(!dir.join("evil.txt").exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn extracts_one_file_to_temp_for_viewing() {
        let dir = scratch("temp");
        let zip = sample_zip(&dir);
        let path = temp_copy(&zip, "docs/sub/a.txt", None).unwrap();
        assert!(path.ends_with("a.txt"));
        assert_eq!(fs::read_to_string(&path).unwrap(), "aaa");
        assert!(temp_copy(&zip, "../evil.txt", None).is_err());
        fs::remove_dir_all(&dir).unwrap();
    }

    fn store() -> Options {
        Options { level: Some(0), ..Options::default() }
    }

    fn quiet_job<'a>(cancel: &'a AtomicBool, report: &'a mut dyn FnMut(&Progress), ask: &'a mut dyn FnMut(&Conflict) -> Answer) -> Job<'a> {
        Job::new(Overwrite::Replace, cancel, report, ask)
    }

    #[test]
    fn deletes_adds_and_tests_entries() {
        let dir = scratch("edit");
        let zip = sample_zip(&dir);
        let cancel = AtomicBool::new(false);
        let (mut report, mut ask) = (|_: &Progress| {}, |_: &Conflict| Answer::Cancel);

        // Delete a folder (with everything inside) and a file.
        let mut job = quiet_job(&cancel, &mut report, &mut ask);
        delete_entries(&zip, &["docs".into(), "top.txt".into()], None, &mut job).unwrap();
        assert_eq!(job.summary.files, 3, "docs/readme.txt, docs/sub/a.txt, top.txt");
        let top = read_archive(&zip, "", fs_ops::SortSpec::default(), None).unwrap();
        assert_eq!(names(&top), [("empty".into(), true)]);

        // Add a file and a folder under empty/, then replace the file.
        let src = dir.join("src");
        fs::create_dir_all(src.join("pics")).unwrap();
        fs::write(src.join("new.txt"), "new").unwrap();
        fs::write(src.join("pics").join("p.txt"), "p").unwrap();
        let sources = [src.join("new.txt").display().to_string(), src.join("pics").display().to_string()];
        let mut job = quiet_job(&cancel, &mut report, &mut ask);
        add_entries(&zip, "empty", &sources, &store(), false, &mut job).unwrap();
        assert_eq!((job.summary.files, job.summary.errors.len()), (2, 0));
        fs::write(src.join("new.txt"), "newer").unwrap();
        let mut job = quiet_job(&cancel, &mut report, &mut ask);
        add_entries(&zip, "empty", &sources[..1], &store(), false, &mut job).unwrap(); // stored, so the test below can damage it
        let inside = read_archive(&zip, "empty", fs_ops::SortSpec::default(), None).unwrap();
        assert_eq!(names(&inside), [("pics".into(), true), ("new.txt".into(), false)]);
        assert_eq!(inside.entries.iter().find(|e| e.name == "new").unwrap().size, 5, "replaced, not doubled");
        assert!(!dir.join("sample.zip.part").exists());

        // Every entry reads back with a good checksum.
        let mut job = quiet_job(&cancel, &mut report, &mut ask);
        test_one(&zip, None, &mut job).unwrap();
        assert_eq!(job.summary.errors.len(), 0, "{:?}", job.summary.errors);
        assert!(job.summary.files >= 3, "../evil.txt, empty/new.txt, empty/pics/p.txt");

        // A damaged archive is reported, not silently passed.
        let bytes = fs::read(&zip).unwrap();
        let bad = dir.join("bad.zip");
        let mut damaged = bytes.clone();
        let at = damaged.windows(5).position(|w| w == b"newer").expect("stored text");
        damaged[at] = b'X';
        fs::write(&bad, damaged).unwrap();
        let mut job = quiet_job(&cancel, &mut report, &mut ask);
        test_one(&bad, None, &mut job).unwrap();
        assert_eq!(job.summary.errors.len(), 1, "{:?}", job.summary.errors);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn zip_slip_names_are_rejected() {
        assert_eq!(safe_relative("a/b.txt"), Some(PathBuf::from("a").join("b.txt")));
        for bad in ["../x", "a/../../x", "/", "C:x", "a/./b"] {
            assert!(safe_relative(bad).is_none(), "{bad}");
        }
        assert_eq!(safe_relative("/abs/x"), Some(PathBuf::from("abs").join("x"))); // leading / is stripped
    }

    /// Runs `work` with a job that asks nothing and returns what it reported.
    fn run(work: impl FnOnce(&mut Job) -> Result<(), OpError>) -> Result<Summary, OpError> {
        let cancel = AtomicBool::new(false);
        let (mut report, mut ask) = (|_: &Progress| {}, |_: &Conflict| Answer::Cancel);
        let mut job = quiet_job(&cancel, &mut report, &mut ask);
        work(&mut job)?;
        Ok(job.summary)
    }

    /// A folder with a big file, a text, an empty file, an empty folder and a name with accents.
    fn sample_tree(dir: &Path) -> (Vec<String>, Vec<u8>) {
        let src = dir.join("tree");
        fs::create_dir_all(src.join("sub/empty dir")).unwrap();
        // Doesn't shrink, so that it fills several volumes.
        let mut x = 12345u32;
        let big: Vec<u8> = (0..300_000).map(|_| { x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223); (x >> 24) as u8 }).collect();
        fs::write(src.join("big.bin"), &big).unwrap();
        fs::write(src.join("sub/été.txt"), "été ".repeat(500)).unwrap();
        fs::write(src.join("sub/nothing.txt"), "").unwrap();
        let old = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_720_000_000);
        File::options().write(true).open(src.join("big.bin")).unwrap().set_modified(old).unwrap();
        (vec![src.display().to_string()], big)
    }

    fn check_tree(out: &Path, big: &[u8]) {
        assert!(fs::read(out.join("tree/big.bin")).unwrap() == big);
        assert_eq!(fs::read_to_string(out.join("tree/sub/été.txt")).unwrap(), "été ".repeat(500));
        assert_eq!(fs::metadata(out.join("tree/sub/nothing.txt")).unwrap().len(), 0);
        assert!(out.join("tree/sub/empty dir").is_dir());
        let date = fs::metadata(out.join("tree/big.bin")).unwrap().modified().unwrap();
        assert_eq!(date, std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_720_000_000), "files keep their date");
    }

    fn is_password(r: Result<impl Sized, OpError>) -> bool {
        r.err().is_some_and(|e| e.kind == ErrorKind::Password)
    }

    #[test]
    fn zip_and_7z_with_and_without_password_and_volumes() {
        let dir = scratch("formats");
        let (sources, big) = sample_tree(&dir);
        for ext in ["zip", "7z"] {
            for (n, (password, volume, names_hidden)) in [(None, None, false), (Some("Pässwort"), None, false), (Some("pw"), Some(100_000), ext == "7z")].into_iter().enumerate() {
                let what = format!("{ext} {n}");
                let dest = dir.join(format!("a{n}.{ext}"));
                let options = Options { password: password.map(str::to_string), volume, solid: true, encrypt_names: names_hidden, ..Options::default() };
                let s = run(|job| pack_items(&sources, &dest, &options, job)).unwrap();
                assert_eq!((s.files, s.errors.len()), (3, 0), "{what}: {:?}", s.errors);
                let first = if volume.is_some() && ext == "7z" { dir.join(format!("a{n}.7z.001")) } else { dest.clone() };
                let pieces = volumes::pieces(&first);
                assert_eq!(pieces.len() > 3, volume.is_some(), "{what}: {pieces:?}");
                assert!(pieces.iter().all(|p| fs::metadata(p).unwrap().len() <= volume.unwrap_or(u64::MAX)));
                assert!(!part_name(&dest).exists());

                let sort = fs_ops::SortSpec::default;
                assert_eq!(is_password(read_archive(&first, "", sort(), None)), names_hidden, "{what}");
                let inside = read_archive(&first, "tree/sub", sort(), password).unwrap();
                assert_eq!(names(&inside), [("empty dir".into(), true), ("été.txt".into(), false), ("nothing.txt".into(), false)], "{what}");
                assert_eq!((inside.encrypted, inside.fixed.is_some()), (password.is_some(), volume.is_some()), "{what}");

                let out = dir.join(format!("out-{ext}-{n}"));
                fs::create_dir_all(out.join("tree")).unwrap();
                fs::write(out.join("tree/big.bin"), "mine").unwrap();
                if password.is_some() {
                    assert!(is_password(run(|job| unpack_all(&first, &out, None, job))), "{what}");
                    assert!(is_password(run(|job| unpack_all(&first, &out, Some("wrong"), job))), "{what}");
                    assert!(is_password(run(|job| test_one(&first, Some("wrong"), job))), "{what}");
                    assert_eq!(fs::read_to_string(out.join("tree/big.bin")).unwrap(), "mine", "{what}: a wrong password spoils nothing");
                }
                let s = run(|job| unpack_all(&first, &out, password, job)).unwrap();
                assert_eq!((s.files, s.errors.len()), (3, 0), "{what}: {:?}", s.errors);
                check_tree(&out, &big);
                let s = run(|job| test_one(&first, password, job)).unwrap();
                assert_eq!((s.files, s.errors.len()), (3, 0), "{what}: {:?}", s.errors);
                let temp = temp_copy(&first, "tree/sub/été.txt", password).unwrap();
                assert_eq!(fs::read_to_string(temp).unwrap(), "été ".repeat(500));
                if volume.is_some() {
                    assert!(run(|job| delete_entries(&first, &["tree".into()], password, job)).is_err(), "split archives are only read");
                    fs::remove_file(&pieces[1]).unwrap();
                    assert!(read_archive(&first, "", sort(), password).is_err(), "{what}: a missing piece is noticed");
                }
            }
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn changing_an_encrypted_archive_keeps_it_readable() {
        let dir = scratch("change");
        let (sources, _) = sample_tree(&dir);
        let note = dir.join("note.txt");
        fs::write(&note, "hello").unwrap();
        for ext in ["zip", "7z"] {
            let arc = dir.join(format!("c.{ext}"));
            let secret = Options { password: Some("s".into()), solid: true, ..Options::default() };
            run(|job| pack_items(&sources, &arc, &secret, job)).unwrap();
            let wrong = Options { password: Some("other".into()), ..secret.clone() };
            assert!(is_password(run(|job| add_entries(&arc, "", &[note.display().to_string()], &wrong, false, job))), "{ext}: one password per archive");
            // A file is added next to the others, then one of a solid block goes.
            let s = run(|job| add_entries(&arc, "tree/new", &[note.display().to_string()], &secret, false, job)).unwrap();
            assert_eq!((s.files, s.errors.len()), (1, 0), "{ext}: {:?}", s.errors);
            let s = run(|job| delete_entries(&arc, &["tree/big.bin".into()], Some("s"), job)).unwrap();
            assert_eq!(s.files, 1);
            let s = run(|job| test_one(&arc, Some("s"), job)).unwrap();
            assert_eq!((s.files, s.errors.len()), (3, 0), "{ext}: {:?}", s.errors);
            assert_eq!(fs::read_to_string(temp_copy(&arc, "tree/new/note.txt", Some("s")).unwrap()).unwrap(), "hello");
            assert!(is_password(temp_copy(&arc, "tree/new/note.txt", None)), "{ext}: what is added is encrypted too");
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn copies_between_archives_and_moves_into_one() {
        let dir = scratch("between");
        let (sources, big) = sample_tree(&dir);
        let none = Options::default();
        let (zip, seven) = (dir.join("a.zip"), dir.join("a.7z"));
        run(|job| pack_items(&sources, &zip, &none, job)).unwrap();
        run(|job| pack_items(&sources, &seven, &none, job)).unwrap();
        for (from, to) in [(&zip, "b.zip"), (&seven, "c.zip"), (&zip, "d.7z")] {
            let to = dir.join(to);
            let note = dir.join("note.txt");
            fs::write(&note, "hello").unwrap();
            run(|job| pack_items(&[note.display().to_string()], &to, &none, job)).unwrap();
            for _ in 0..2 {
                // The second time replaces.
                let s = run(|job| copy_between(from, &["tree/sub".into(), "tree/big.bin".into()], None, &to, "in/här", &none, job)).unwrap();
                assert_eq!((s.files, s.errors.len()), (3, 0), "{to:?}: {:?}", s.errors);
            }
            let out = dir.join("out").join(to.file_name().unwrap());
            fs::create_dir_all(&out).unwrap();
            let s = run(|job| unpack_all(&to, &out, None, job)).unwrap();
            assert_eq!((s.files, s.errors.len()), (4, 0), "{to:?}: {:?}", s.errors);
            fs::rename(out.join("in/här"), out.join("tree")).unwrap();
            check_tree(&out, &big);
        }
        assert!(run(|job| copy_between(&zip, &["tree".into()], None, &zip, "x", &none, job)).is_err());

        // F6: the originals go once they are in the archive.
        let s = run(|job| add_entries(&zip, "moved", &sources, &none, true, job)).unwrap();
        assert_eq!(s.errors.len(), 0, "{:?}", s.errors);
        assert!(!Path::new(&sources[0]).exists());
        let s = run(|job| test_one(&zip, None, job)).unwrap();
        assert_eq!((s.files, s.errors.len()), (6, 0));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn reads_rar_archives() {
        use rars::{ArchiveVersion, Builder};
        let dir = scratch("rar");
        let (sources, big) = sample_tree(&dir);
        let root = Path::new(&sources[0]);
        for (n, (version, password, solid, volume)) in [
            (ArchiveVersion::Rar50, None, false, None),
            (ArchiveVersion::Rar50, Some("pw"), true, None),
            (ArchiveVersion::Rar50, None, false, Some(100_000)),
            (ArchiveVersion::Rar50, Some("pw"), false, Some(100_000)),
            (ArchiveVersion::Rar29, Some("pw"), false, None),
            (ArchiveVersion::Rar29, None, true, None),
        ]
        .into_iter()
        .enumerate()
        {
            let mut b = Builder::new(version).solid(solid).volume_size(volume).password(password.map(|p| p.as_bytes().to_vec()));
            for name in ["tree/big.bin", "tree/sub/été.txt", "tree/sub/nothing.txt", "tree/sub/empty dir"] {
                b.add_path(&root.join(&name[5..]), name.as_bytes()).unwrap();
            }
            let first = if volume.is_some() {
                for (i, v) in b.build_volumes(None).unwrap().into_iter().enumerate() {
                    fs::write(dir.join(format!("r{n}.part{}.rar", i + 1)), v).unwrap();
                }
                assert!(dir.join(format!("r{n}.part4.rar")).exists());
                dir.join(format!("r{n}.part2.rar")) // any of them opens the set
            } else {
                b.write_to_path(&dir.join(format!("r{n}.rar")), None).unwrap();
                dir.join(format!("r{n}.rar"))
            };
            let sort = fs_ops::SortSpec::default;
            let inside = read_archive(&first, "tree/sub", sort(), password).unwrap();
            assert_eq!(names(&inside), [("empty dir".into(), true), ("été.txt".into(), false), ("nothing.txt".into(), false)], "{n}");
            assert_eq!((inside.encrypted, inside.fixed.is_some()), (password.is_some(), true), "{n}");
            let out = dir.join(format!("out-{n}"));
            fs::create_dir_all(&out).unwrap();
            if password.is_some() {
                assert!(is_password(run(|job| unpack_all(&first, &out, None, job))), "{n}");
                assert!(is_password(run(|job| unpack_all(&first, &out, Some("wrong"), job))), "{n}");
            }
            let s = run(|job| unpack_all(&first, &out, password, job)).unwrap();
            assert_eq!((s.files, s.errors.len()), (3, 0), "{n}: {:?}", s.errors);
            check_tree(&out, &big);
            let s = run(|job| test_one(&first, password, job)).unwrap();
            assert_eq!((s.files, s.errors.len()), (3, 0), "{n}: {:?}", s.errors);
            let temp = temp_copy(&first, "tree/sub/été.txt", password).unwrap();
            assert_eq!(fs::read_to_string(temp).unwrap(), "été ".repeat(500));
            assert!(run(|job| delete_entries(&first, &["tree".into()], password, job)).is_err());
        }
        // A damaged file is named; the others still come out.
        let mut bytes = fs::read(dir.join("r0.rar")).unwrap();
        bytes[5000] ^= 0xFF;
        fs::write(dir.join("bad.rar"), bytes).unwrap();
        let s = run(|job| test_one(&dir.join("bad.rar"), None, job)).unwrap();
        assert_eq!((s.files, s.errors.len()), (2, 1), "{:?}", s.errors);
        fs::remove_dir_all(&dir).unwrap();
    }
}
