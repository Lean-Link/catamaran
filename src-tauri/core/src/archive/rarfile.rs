//! RAR archives, for reading only: listing, extracting and testing, in volumes and with a password.
//! Packing RAR needs the RAR program (Options > Packer > External packers).

use super::{password_error, Each, Item};
use crate::file_ops::{ErrorKind, OpError};
use rars::{Archive, ArchiveMember, ArchiveReadOptions, ArchiveReader, ExtractionDecision, ExtractionErrorAction};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};

/// Dictionaries up to this size are accepted: one names how much memory reading takes.
const MAX_DICTIONARY: u64 = 1 << 30;

pub struct Rar {
    volumes: Vec<Archive>,
    members: Vec<ArchiveMember>,
    password: Option<Vec<u8>>,
    pub items: Vec<Item>,
}

/// The first volume of the set `path` is in: `x.part2.rar` -> `x.part1.rar`, `x.r05` -> `x.rar`.
pub fn first_volume(path: &Path) -> PathBuf {
    let Some(name) = rars::volume_name::parse(path) else { return path.to_path_buf() };
    if name.index == Some(0) || name.index.is_none() {
        return path.to_path_buf();
    }
    let first = match name.naming {
        rars::volume_name::VolumeNaming::Part => rars::volume_name::part_style(path, 0, name.width),
        rars::volume_name::VolumeNaming::Old => Some(path.with_extension("rar")),
    };
    first.filter(|p| p.is_file()).unwrap_or_else(|| path.to_path_buf())
}

fn failed(path: &Path, given: bool, e: &rars::Error) -> OpError {
    match e.kind() {
        rars::ErrorKind::PasswordRequired => password_error(path, given),
        rars::ErrorKind::BadPassword => password_error(path, true),
        _ => OpError::new(ErrorKind::Other, format!("{}: {e}", path.display())),
    }
}

impl Rar {
    pub fn open(path: &Path, password: Option<&str>) -> Result<Self, OpError> {
        let password = password.filter(|p| !p.is_empty()).map(|p| p.as_bytes().to_vec());
        let options = ArchiveReadOptions::with_optional_password(password.as_deref());
        let read = |p: &Path| ArchiveReader::read_path_with_options(p, options).map_err(|e| failed(p, password.is_some(), &e));
        let first_path = first_volume(path);
        let first = read(&first_path)?;
        let mut volumes = vec![first];
        while volumes.last().and_then(Archive::has_next_volume) == Some(true) || (volumes[0].is_volume() && volumes.last().and_then(Archive::has_next_volume).is_none()) {
            match volumes[0].volume_path(&first_path, volumes.len()) {
                Some(p) if p.is_file() => volumes.push(read(&p)?),
                Some(p) if volumes.last().and_then(Archive::has_next_volume) == Some(true) => {
                    return Err(OpError::new(ErrorKind::NotFound, format!("{}: this volume of the archive is missing", p.display())))
                }
                _ => break,
            }
        }
        let members = if volumes.len() == 1 && !volumes[0].is_volume() {
            volumes[0].members().collect()
        } else {
            rars::volume_members(&volumes).map_err(|e| failed(path, password.is_some(), &e))?
        };
        let encoding = volumes[0].detect_legacy_name_encoding();
        let items = members
            .iter()
            .map(|m| Item {
                name: m.decoded_name(encoding).map(|n| String::from_utf8_lossy(&n).into_owned()).unwrap_or_else(|_| m.meta.name_lossy()).replace('\\', "/"),
                is_dir: m.meta.is_directory,
                size: m.meta.unpacked_size,
                modified: m.times().ok().and_then(|t| t.modified).map(|t| {
                    let ns = t.unix_nanoseconds().clamp(0, i64::MAX as i128) as u64;
                    super::times::wall_ms(std::time::UNIX_EPOCH + std::time::Duration::from_nanos(ns))
                }),
                encrypted: m.meta.is_encrypted,
            })
            .collect();
        Ok(Self { volumes, members, password, items })
    }

    /// The reader pushes data to a writer, so it runs in a thread of its own and hands blocks over.
    pub fn read(&mut self, path: &Path, wanted: &[bool], each: Each) -> Result<(), OpError> {
        let given = self.password.is_some();
        if !given && self.items.iter().zip(wanted).any(|(it, &w)| w && it.encrypted) {
            return Err(password_error(path, false));
        }
        for i in (0..self.items.len()).filter(|&i| wanted[i] && !self.members[i].meta.has_payload()) {
            // Folders, and links: a link has no data of its own.
            let link = self.members[i].meta.is_redirection;
            if !(if link { each(i, Err("a link, not extracted".into())) } else { each(i, Ok(&mut io::empty())) }) {
                return Ok(());
            }
        }
        let files: Vec<usize> = (0..self.items.len()).filter(|&i| self.members[i].meta.has_payload()).collect();
        if !files.iter().any(|&i| wanted[i]) {
            return Ok(());
        }
        let options = ArchiveReadOptions::with_optional_password(self.password.as_deref())
            .with_max_rar50_dictionary_bytes(MAX_DICTIONARY)
            .with_solid_skip_budget(u64::MAX);
        let (tx, rx) = sync_channel::<Block>(8);
        let (volumes, members, files) = (&self.volumes, &self.members, &files);
        std::thread::scope(|s| {
            let worker = s.spawn(move || run(volumes, members, files, wanted, options, tx));
            let mut bad_password = false;
            let mut going = true;
            while let Ok(block) = rx.recv() {
                let Block::Start(i) = block else { continue };
                let mut r = Blocks { rx: &rx, block: Vec::new(), at: 0, over: false, bad_password: false };
                going = each(i, Ok(&mut r));
                bad_password |= r.bad_password;
                if !going || bad_password {
                    break;
                }
                r.skip_rest();
            }
            drop(rx); // the worker's next block fails, which stops it
            let done = worker.join().unwrap_or_else(|_| Err(rars::Error::InvalidHeader("the archive can't be read")));
            match done {
                _ if bad_password => Err(password_error(path, true)),
                Err(e) if going => Err(failed(path, given, &e)),
                _ => Ok(()),
            }
        })
    }
}

enum Block {
    Start(usize),
    Data(Vec<u8>),
    /// The file is complete, and its checksum was right.
    End,
    Failed { message: String, password: bool },
}

struct Push(SyncSender<Block>);

impl Write for Push {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.send(Block::Data(buf.to_vec())).map_err(|_| io::Error::other("stopped"))?;
        Ok(buf.len())
    }
    /// Called once, when the file has been checked.
    fn flush(&mut self) -> io::Result<()> {
        self.0.send(Block::End).map_err(|_| io::Error::other("stopped"))
    }
}

fn run(volumes: &[Archive], members: &[ArchiveMember], files: &[usize], wanted: &[bool], options: ArchiveReadOptions<'_>, tx: SyncSender<Block>) -> rars::Result<()> {
    let mut next = files.iter().copied();
    let last = files.iter().copied().filter(|&i| wanted[i]).next_back().unwrap_or(0);
    let start = |i: usize| -> rars::Result<Box<dyn Write>> {
        tx.send(Block::Start(i)).map_err(|_| rars::Error::Cancelled)?;
        Ok(Box::new(Push(tx.clone())))
    };
    let stop_or = |e: &rars::Error| tx.send(Block::Failed { message: e.to_string(), password: is_password(e) }).is_ok();
    if let [only] = volumes {
        only.extract_with_control_and_errors(
            options,
            |m| {
                if !m.meta.has_payload() {
                    return Ok(ExtractionDecision::Skip);
                }
                match next.next() {
                    Some(i) if i > last => Ok(ExtractionDecision::Stop),
                    Some(i) if wanted[i] => start(i).map(ExtractionDecision::Extract),
                    _ => Ok(ExtractionDecision::Skip),
                }
            },
            |_, e| Ok(if stop_or(e) && !is_password(e) { ExtractionErrorAction::Continue } else { ExtractionErrorAction::Abort }),
        )?;
        return Ok(());
    }
    // A set of volumes is always read whole.
    let result = rars::extract_volumes_to_with_options(volumes, options, |m| {
        if m.is_directory {
            return Ok(Box::new(io::sink()));
        }
        match next.find(|&i| members[i].meta.name == m.name) {
            Some(i) if wanted[i] => start(i),
            _ => Ok(Box::new(io::sink())),
        }
    });
    if let Err(e) = &result {
        stop_or(e);
    }
    result
}

fn is_password(e: &rars::Error) -> bool {
    matches!(e.kind(), rars::ErrorKind::BadPassword | rars::ErrorKind::PasswordRequired)
}

/// The blocks of one file, read one after the other.
struct Blocks<'a> {
    rx: &'a Receiver<Block>,
    block: Vec<u8>,
    at: usize,
    over: bool,
    bad_password: bool,
}

impl Blocks<'_> {
    fn skip_rest(&mut self) {
        let mut buf = [0; 4096];
        while matches!(self.read(&mut buf), Ok(n) if n > 0) {}
    }
}

impl Read for Blocks<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        while self.at == self.block.len() {
            if self.over {
                return Ok(0);
            }
            match self.rx.recv() {
                Ok(Block::Data(d)) => (self.block, self.at) = (d, 0),
                Ok(Block::End) => self.over = true,
                Ok(Block::Failed { message, password }) => {
                    self.over = true;
                    self.bad_password = password;
                    return Err(io::Error::other(message));
                }
                Ok(Block::Start(_)) | Err(_) => {
                    self.over = true;
                    return Err(io::Error::other("the archive ended too early"));
                }
            }
        }
        let n = buf.len().min(self.block.len() - self.at);
        buf[..n].copy_from_slice(&self.block[self.at..self.at + n]);
        self.at += n;
        Ok(n)
    }
}
