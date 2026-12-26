//! Archives split into several files: reading them as one, and writing them.
//!
//! `x.7z.001`, `x.7z.002`… (and `x.zip.001`…) are one file cut into pieces. A split zip is
//! `x.z01`, `x.z02`… and `x.zip` last; its own table of contents says which piece each entry is
//! in (see zipraw.rs).

use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

/// The files of the archive that `path` belongs to, in order; just `path` when it isn't split.
pub fn pieces(path: &Path) -> Vec<PathBuf> {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let lower = name.to_lowercase();
    if lower.ends_with(".001") {
        let stem = &name[..name.len() - 3];
        let more = (1..).map(|n| path.with_file_name(format!("{stem}{n:03}"))).take_while(|p| p.is_file());
        let all: Vec<_> = more.collect();
        return if all.is_empty() { vec![path.to_path_buf()] } else { all };
    }
    if lower.ends_with(".zip") {
        let mut all: Vec<_> = (1..).map(|n| zip_piece(path, n)).take_while(|p| p.is_file()).collect();
        all.push(path.to_path_buf());
        return all;
    }
    vec![path.to_path_buf()]
}

/// `x.zip` -> `x.z01` for the first piece.
pub fn zip_piece(zip: &Path, number: usize) -> PathBuf {
    zip.with_extension(format!("z{number:02}"))
}

/// Several files, then some bytes from memory, read as one.
pub struct Volumes {
    parts: Vec<(File, u64)>,
    /// Where each part starts, and where the last one ends.
    starts: Vec<u64>,
    /// Instead of what the files hold from `tail_at` on.
    tail: Vec<u8>,
    tail_at: u64,
    pos: u64,
}

impl Volumes {
    pub fn open(paths: &[PathBuf]) -> io::Result<Self> {
        let mut parts = Vec::new();
        let mut starts = vec![0];
        for p in paths {
            let file = File::open(p).map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", p.display())))?;
            let len = file.metadata()?.len();
            starts.push(starts[starts.len() - 1] + len);
            parts.push((file, len));
        }
        let end = starts[starts.len() - 1];
        Ok(Self { parts, starts, tail: Vec::new(), tail_at: end, pos: 0 })
    }

    pub fn count(&self) -> usize {
        self.parts.len()
    }

    /// Where piece `n` starts.
    pub fn start_of(&self, n: usize) -> Option<u64> {
        (n < self.parts.len()).then(|| self.starts[n])
    }

    pub fn len(&self) -> u64 {
        self.tail_at + self.tail.len() as u64
    }

    /// Puts `tail` in place of everything from `at` on.
    pub fn set_tail(&mut self, at: u64, tail: Vec<u8>) {
        self.tail_at = at.min(self.tail_at);
        self.tail = tail;
    }

    pub fn read_at(&mut self, at: u64, len: usize) -> io::Result<Vec<u8>> {
        let mut buf = vec![0; len];
        self.seek(SeekFrom::Start(at))?;
        self.read_exact(&mut buf)?;
        Ok(buf)
    }
}

impl Read for Volumes {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        if self.pos >= self.tail_at {
            let from = usize::try_from(self.pos - self.tail_at).unwrap_or(usize::MAX).min(self.tail.len());
            let n = buf.len().min(self.tail.len() - from);
            buf[..n].copy_from_slice(&self.tail[from..from + n]);
            self.pos += n as u64;
            return Ok(n);
        }
        let i = self.starts.partition_point(|&s| s <= self.pos) - 1;
        let (file, len) = &mut self.parts[i];
        let inside = self.pos - self.starts[i];
        let left = (*len - inside).min(self.tail_at - self.pos);
        let n = buf.len().min(usize::try_from(left).unwrap_or(usize::MAX));
        file.seek(SeekFrom::Start(inside))?;
        let n = file.read(&mut buf[..n])?;
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for Volumes {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let pos = match to {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::End(d) => self.len().checked_add_signed(d),
            SeekFrom::Current(d) => self.pos.checked_add_signed(d),
        };
        self.pos = pos.ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "seek before the start"))?;
        Ok(self.pos)
    }
}

/// How the pieces of a written archive are named.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Naming {
    /// `x.z01`, `x.z02`…, `x.zip` last.
    Zip,
    /// `x.7z.001`, `x.7z.002`…
    Numbered,
}

/// Writes an archive in pieces of at most `limit` bytes (or one file without a limit). The files
/// have temporary names until `finish`, and are removed when it isn't reached.
pub struct Splitter {
    dest: PathBuf,
    naming: Naming,
    limit: Option<u64>,
    file: Option<io::BufWriter<File>>,
    parts: Vec<PathBuf>,
    /// Bytes in the current piece.
    at: u64,
    done: bool,
}

impl Splitter {
    pub fn create(dest: &Path, naming: Naming, limit: Option<u64>) -> io::Result<Self> {
        let mut s = Self { dest: dest.to_path_buf(), naming, limit, file: None, parts: Vec::new(), at: 0, done: false };
        s.next_piece()?;
        Ok(s)
    }

    fn next_piece(&mut self) -> io::Result<()> {
        if let Some(mut f) = self.file.take() {
            f.flush()?;
            f.get_ref().sync_all()?;
        }
        let mut name = self.dest.file_name().unwrap_or_default().to_os_string();
        name.push(format!(".{:03}.part", self.parts.len() + 1));
        let path = self.dest.with_file_name(name);
        self.file = Some(io::BufWriter::with_capacity(1 << 18, File::create(&path)?));
        self.parts.push(path);
        self.at = 0;
        Ok(())
    }

    /// Which piece the next byte goes to (from 0), and where in it.
    pub fn place(&self) -> (usize, u64) {
        (self.parts.len() - 1, self.at)
    }

    /// Goes on to the next piece when `len` bytes don't fit into this one.
    pub fn keep_together(&mut self, len: u64) -> io::Result<()> {
        match self.limit {
            Some(limit) if self.at > 0 && self.at + len > limit => self.next_piece(),
            _ => Ok(()),
        }
    }

    pub fn is_temp(&self, path: &Path) -> bool {
        self.parts.iter().any(|p| p == path)
    }

    /// Gives the files their names, replacing an archive of that name with all its pieces.
    pub fn finish(mut self) -> io::Result<Vec<PathBuf>> {
        if let Some(mut f) = self.file.take() {
            f.flush()?;
            f.get_ref().sync_all()?;
        }
        let count = self.parts.len();
        let first = match self.naming {
            Naming::Zip => self.dest.clone(),
            Naming::Numbered => numbered(&self.dest, 1),
        };
        for old in pieces(&first).into_iter().chain([self.dest.clone()]) {
            if old.is_file() {
                crate::file_ops::make_writable(&old);
                fs::remove_file(&old)?;
            }
        }
        let mut names = Vec::new();
        for (i, part) in self.parts.iter().enumerate() {
            let name = match self.naming {
                _ if count == 1 => self.dest.clone(),
                Naming::Zip if i + 1 == count => self.dest.clone(),
                Naming::Zip => zip_piece(&self.dest, i + 1),
                Naming::Numbered => numbered(&self.dest, i + 1),
            };
            fs::rename(part, &name)?;
            names.push(name);
        }
        self.done = true;
        Ok(names)
    }
}

fn numbered(dest: &Path, number: usize) -> PathBuf {
    let mut name = dest.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{number:03}"));
    dest.with_file_name(name)
}

impl Write for Splitter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let mut n = buf.len();
        if let Some(limit) = self.limit {
            if self.at >= limit && n > 0 {
                self.next_piece()?;
            }
            n = n.min(usize::try_from(limit - self.at).unwrap_or(usize::MAX));
        }
        let n = self.file.as_mut().expect("open until finish").write(&buf[..n])?;
        self.at += n as u64;
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.as_mut().map_or(Ok(()), |f| f.flush())
    }
}

impl Drop for Splitter {
    fn drop(&mut self) {
        if !self.done {
            self.file = None;
            for p in &self.parts {
                let _ = fs::remove_file(p);
            }
        }
    }
}
