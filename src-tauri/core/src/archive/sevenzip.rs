//! 7z archives: read, written, and changed (blocks of which nothing goes are copied as they are).

use super::volumes::{pieces, Naming, Splitter, Volumes};
use super::{password_error, Each, Item, Options, SourceFile, Watched};
use crate::file_ops::{ErrorKind, Job, OpError};
use sevenz_rust2::encoder_options::{AesEncoderOptions, Lzma2Options};
use sevenz_rust2::{Archive, ArchiveEntry, ArchiveWriter, BlockDecoder, EncoderConfiguration, EncoderMethod, NtTime, Password};
use std::cell::RefCell;
use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::time::SystemTime;

type Reader = BufReader<Volumes>;

pub struct SevenZ {
    file: Reader,
    archive: Archive,
    password: Password,
    given: bool,
    /// The list of names is encrypted too.
    names_encrypted: bool,
    pub items: Vec<Item>,
}

fn failed(path: &Path, given: bool, e: sevenz_rust2::Error) -> OpError {
    use sevenz_rust2::Error as E;
    match e {
        E::PasswordRequired | E::MaybeBadPassword(_) => password_error(path, given),
        E::Io(e, what) if what.is_empty() => OpError::new(ErrorKind::Other, format!("{}: {e}", path.display())),
        E::ChecksumVerificationFailed | E::NextHeaderCrcMismatch => OpError::new(ErrorKind::Other, format!("{}: wrong checksum, the archive is damaged", path.display())),
        E::BadSignature(_) => OpError::new(ErrorKind::Other, format!("{}: not a readable 7z file", path.display())),
        E::UnsupportedCompressionMethod(m) => OpError::new(ErrorKind::Other, format!("{}: the compression method {m} isn't supported", path.display())),
        e => OpError::new(ErrorKind::Other, format!("{}: {e}", path.display())),
    }
}

impl SevenZ {
    pub fn open(path: &Path, password: Option<&str>) -> Result<Self, OpError> {
        let given = password.is_some_and(|p| !p.is_empty());
        let mut file = BufReader::with_capacity(1 << 16, Volumes::open(&pieces(path)).map_err(|e| OpError::io(path, &e))?);
        let pw = password.map_or_else(Password::empty, Password::from);
        let (archive, names_encrypted) = match Archive::read(&mut file, &Password::empty()) {
            Ok(a) => (a, false),
            Err(sevenz_rust2::Error::PasswordRequired | sevenz_rust2::Error::MaybeBadPassword(_)) if given => {
                file.seek(SeekFrom::Start(0)).map_err(|e| OpError::io(path, &e))?;
                // With a wrong password the header is noise, which fails in many ways.
                (Archive::read(&mut file, &pw).map_err(|_| password_error(path, true))?, true)
            }
            Err(e) => return Err(failed(path, given, e)),
        };
        let items = archive
            .files
            .iter()
            .enumerate()
            .map(|(i, f)| Item {
                name: f.name.replace('\\', "/"),
                is_dir: f.is_directory,
                size: f.size,
                modified: f.has_last_modified_date.then(|| super::times::wall_ms(SystemTime::from(f.last_modified_date))),
                encrypted: archive.is_file_encrypted(i) && f.has_stream,
            })
            .collect();
        Ok(Self { file, archive, password: pw, given, names_encrypted, items })
    }

    pub fn read(&mut self, path: &Path, wanted: &[bool], each: Each) -> Result<(), OpError> {
        if !self.given && self.items.iter().zip(wanted).any(|(it, &w)| w && it.encrypted) {
            return Err(password_error(path, false));
        }
        // Which files each block holds, in order: names needn't be unique.
        let archive = &self.archive;
        for block in 0..archive.blocks.len() {
            let files: Vec<usize> = (0..archive.files.len())
                .filter(|&i| archive.stream_map.file_block_index[i] == Some(block) && archive.files[i].has_stream)
                .collect();
            let Some(last) = files.iter().rposition(|&i| wanted[i]) else { continue };
            let (mut n, mut stopped, mut reported) = (0, false, false);
            let encrypted = files.iter().any(|&i| self.items[i].encrypted);
            let done = BlockDecoder::new(threads(), block, archive, &self.password, &mut self.file).for_each_entries(&mut |f: &ArchiveEntry, r: &mut dyn Read| {
                if !f.has_stream {
                    return Ok(true);
                }
                let i = files[n];
                n += 1;
                if wanted[i] {
                    let mut watched = Watched { inner: r, failed: false };
                    stopped = !each(i, Ok(&mut watched));
                    reported = watched.failed;
                }
                Ok(!stopped && n <= last)
            });
            // 7z can't tell a wrong password from damaged data.
            if encrypted && (reported || done.is_err()) {
                return Err(password_error(path, true));
            }
            if let Err(e) = done {
                let i = files[n.saturating_sub(1).min(last)];
                if !reported && !each(i, Err(failed(path, self.given, e).message)) {
                    stopped = true;
                }
                // What follows in this block can't be read either.
                for &k in files.iter().skip(n).filter(|&&k| wanted[k]) {
                    if stopped || !each(k, Err("not read: the data before it is damaged".into())) {
                        return Ok(());
                    }
                }
            }
            if stopped {
                return Ok(());
            }
        }
        for i in (0..archive.files.len()).filter(|&i| wanted[i] && !archive.files[i].has_stream) {
            if !each(i, Ok(&mut io::empty())) {
                break;
            }
        }
        Ok(())
    }

    /// Writes the archive again to `dest` (its own path) without the entries `keep` refuses, and
    /// with `add`.
    pub fn rewrite(&mut self, dest: &Path, keep: &[bool], add: &[SourceFile], options: &Options, job: &mut Job) -> Result<(), OpError> {
        let part = super::part_name(dest);
        let result = (|| {
            let out = File::create(&part).map_err(|e| OpError::io(&part, &e))?;
            let mut w = ArchiveWriter::new(io::BufWriter::with_capacity(1 << 18, out)).map_err(|e| failed(dest, true, e))?;
            // With hidden names, or a password given for encrypted files, new data is encrypted too.
            let encrypts = self.items.iter().any(|i| i.encrypted);
            let password = options.password.as_deref().filter(|p| !p.is_empty() && (encrypts || self.names_encrypted));
            configure(&mut w, options, password, self.names_encrypted);
            let archive = &self.archive;
            for block in 0..archive.blocks.len() {
                if job.cancelled() {
                    return Ok(false);
                }
                let files: Vec<usize> = (0..archive.files.len())
                    .filter(|&i| archive.stream_map.file_block_index[i] == Some(block) && archive.files[i].has_stream)
                    .collect();
                if files.iter().all(|&i| keep[i]) {
                    w.push_raw_block(archive, block, &mut self.file, |f| f.name.clone()).map_err(|e| failed(dest, true, e))?;
                } else if files.iter().any(|&i| keep[i]) {
                    if !self.given && files.iter().any(|&i| self.items[i].encrypted) {
                        return Err(password_error(dest, false));
                    }
                    let mut n = 0;
                    BlockDecoder::new(threads(), block, archive, &self.password, &mut self.file)
                        .for_each_entries(&mut |f: &ArchiveEntry, r: &mut dyn Read| {
                            if !f.has_stream {
                                return Ok(true);
                            }
                            let i = files[n];
                            n += 1;
                            job.tick(Path::new(&f.name));
                            if keep[i] {
                                w.push_archive_entry(f.clone(), Some(r))?;
                            }
                            Ok(!job.cancelled())
                        })
                        .map_err(|e| failed(dest, true, e))?;
                }
            }
            for (i, f) in archive.files.iter().enumerate() {
                if keep[i] && !f.has_stream {
                    w.push_archive_entry(f.clone(), None::<File>).map_err(|e| failed(dest, true, e))?;
                }
            }
            push_files(&mut w, add, options, job, dest)?;
            if job.cancelled() {
                return Ok(false);
            }
            let out = w.finish().map_err(|e| OpError::io(dest, &e))?;
            out.into_inner().map_err(|e| OpError::io(dest, e.error()))?.sync_all().map_err(|e| OpError::io(dest, &e))?;
            Ok(true)
        })();
        // The archive itself has to be closed before it can be replaced.
        self.file = BufReader::new(Volumes::open(&[]).map_err(|e| OpError::io(dest, &e))?);
        super::replace_with(&part, dest, result)
    }
}

fn threads() -> u32 {
    std::thread::available_parallelism().map_or(1, |n| n.get() as u32).clamp(1, 8)
}

fn configure<W: Write + Seek>(w: &mut ArchiveWriter<W>, options: &Options, password: Option<&str>, hide_names: bool) {
    let level = options.level.unwrap_or(5).clamp(0, 9) as u32;
    let packing = if level == 0 {
        EncoderConfiguration::new(EncoderMethod::COPY)
    } else {
        // Blocks of 16 MB at least, so that several processors have something to do.
        EncoderMethod::LZMA2.into_options(Lzma2Options::from_level_mt(level, threads(), 1 << 24))
    };
    let mut methods = Vec::new();
    if let Some(p) = password {
        methods.push(EncoderConfiguration::from(AesEncoderOptions::new(Password::from(p))));
    }
    methods.push(packing);
    w.set_content_methods(methods);
    w.set_encrypt_header(password.is_some() && hide_names);
}

trait IntoOptions {
    fn into_options(self, o: Lzma2Options) -> EncoderConfiguration;
}
impl IntoOptions for EncoderMethod {
    fn into_options(self, o: Lzma2Options) -> EncoderConfiguration {
        EncoderConfiguration::new(self).with_options(o.into())
    }
}

/// Files packed together at most: more makes a smaller archive, but one of them takes longer to read.
const SOLID_BYTES: u64 = 64 << 20;
const SOLID_FILES: usize = 500;

fn push_files<W: Write + Seek>(w: &mut ArchiveWriter<W>, files: &[SourceFile], options: &Options, job: &mut Job, dest: &Path) -> Result<(), OpError> {
    let entry = |f: &SourceFile| {
        let mut e = if f.meta.is_dir() { ArchiveEntry::new_directory(&f.name) } else { ArchiveEntry::new_file(&f.name) };
        if let Ok(t) = f.meta.modified().map(NtTime::try_from) {
            if let Ok(t) = t {
                e.last_modified_date = t;
                e.has_last_modified_date = true;
            }
        }
        #[cfg(windows)]
        {
            e.windows_attributes = std::os::windows::fs::MetadataExt::file_attributes(&f.meta) & 0x37;
            e.has_windows_attributes = true;
        }
        e
    };
    let mut at = 0;
    while at < files.len() {
        if job.cancelled() {
            return Ok(());
        }
        let first = &files[at];
        if first.meta.is_dir() || first.meta.len() == 0 {
            w.push_archive_entry(entry(first), None::<File>).map_err(|e| failed(dest, true, e))?;
            if first.meta.is_dir() { job.summary.dirs += 1 } else { job.summary.files += 1 }
            at += 1;
            continue;
        }
        // The files of one block. Each is opened first: one that can't be is left out.
        let (mut block, mut bytes) = (Vec::new(), 0);
        while at < files.len() && block.len() < SOLID_FILES {
            let f = &files[at];
            if f.meta.is_dir() || f.meta.len() == 0 || (!block.is_empty() && (!options.solid || bytes + f.meta.len() > SOLID_BYTES)) {
                break;
            }
            match File::open(&f.path) {
                Ok(file) => {
                    bytes += f.meta.len();
                    block.push((f, file));
                }
                Err(e) => job.summary.fail(&f.path, &e),
            }
            at += 1;
        }
        if block.is_empty() {
            continue;
        }
        let entries: Vec<ArchiveEntry> = block.iter().map(|(f, _)| entry(f)).collect();
        let shared = RefCell::new(&mut *job);
        let readers: Vec<_> = block
            .into_iter()
            .map(|(f, file)| Counted { file, path: &f.path, job: &shared, started: false }.into())
            .collect();
        let pushed = w.push_archive_entries(entries, readers);
        if let Err(e) = pushed {
            if job.cancelled() {
                return Ok(());
            }
            return Err(failed(dest, true, e));
        }
    }
    Ok(())
}

/// A file being packed: counts, reports, and fails when the job is cancelled.
struct Counted<'a, 'j, 'k> {
    file: File,
    path: &'a Path,
    job: &'a RefCell<&'j mut Job<'k>>,
    started: bool,
}

impl Read for Counted<'_, '_, '_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let mut job = self.job.borrow_mut();
        if job.cancelled() {
            return Err(io::Error::other("cancelled"));
        }
        let n = self.file.read(buf).map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", self.path.display())))?;
        if !self.started {
            self.started = true;
            job.summary.files += 1;
        }
        job.summary.bytes += n as u64;
        job.tick(self.path);
        Ok(n)
    }
}

/// Packs `files` into a new archive, split into pieces of `options.volume` bytes if that is set.
pub fn create(dest: &Path, files: &[SourceFile], options: &Options, job: &mut Job) -> Result<(), OpError> {
    let part = super::part_name(dest);
    let result = (|| {
        let out = File::create(&part).map_err(|e| OpError::io(&part, &e))?;
        let mut w = ArchiveWriter::new(io::BufWriter::with_capacity(1 << 18, out)).map_err(|e| failed(dest, true, e))?;
        configure(&mut w, options, options.password.as_deref().filter(|p| !p.is_empty()), options.encrypt_names);
        push_files(&mut w, files, options, job, dest)?;
        if job.cancelled() {
            return Ok(false);
        }
        let out = w.finish().map_err(|e| OpError::io(dest, &e))?;
        let mut out = out.into_inner().map_err(|e| OpError::io(dest, e.error()))?;
        out.sync_all().map_err(|e| OpError::io(dest, &e))?;
        let len = out.metadata().map_err(|e| OpError::io(dest, &e))?.len();
        if let Some(limit) = options.volume.filter(|&v| v < len) {
            // Cut the finished file into pieces.
            drop(out);
            out = File::open(&part).map_err(|e| OpError::io(&part, &e))?;
            let mut pieces = Splitter::create(dest, Naming::Numbered, Some(limit)).map_err(|e| OpError::io(dest, &e))?;
            let mut buf = vec![0; 1 << 18];
            loop {
                if job.cancelled() {
                    return Ok(false);
                }
                let n = out.read(&mut buf).map_err(|e| OpError::io(&part, &e))?;
                if n == 0 {
                    break;
                }
                pieces.write_all(&buf[..n]).map_err(|e| OpError::io(dest, &e))?;
            }
            pieces.finish().map_err(|e| OpError::io(dest, &e))?;
            return Ok(false); // the pieces are in place, the whole file goes
        }
        Ok(true)
    })();
    super::replace_with(&part, dest, result)
}

