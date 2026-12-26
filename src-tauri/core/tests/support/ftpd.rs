//! A little FTP server for the tests, on 127.0.0.1 only. User "me", password "secret", or
//! anonymous. It serves one folder and can misbehave on demand.

use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Clone, Default)]
pub struct Manner {
    /// No MLSD, EPSV or MFMT: LIST in the DOS form ("dos") or `ls -l` ("unix").
    pub old: Option<&'static str>,
    /// Breaks the first transfer off after so many bytes, control connection included.
    pub break_after: Option<u64>,
    /// Refuses REST.
    pub no_rest: bool,
    pub mode_z: bool,
}

pub struct Ftpd {
    pub port: u16,
    pub root: PathBuf,
    /// Every command received (passwords too: they are the tests' own).
    pub seen: Arc<Mutex<Vec<String>>>,
}

impl Ftpd {
    pub fn start(root: &Path, manner: Manner) -> Self {
        Self::on(TcpListener::bind("127.0.0.1:0").unwrap(), root, manner)
    }

    pub fn on(listener: TcpListener, root: &Path, manner: Manner) -> Self {
        let port = listener.local_addr().unwrap().port();
        let seen: Arc<Mutex<Vec<String>>> = Arc::default();
        let left = Arc::new(AtomicU64::new(manner.break_after.unwrap_or(u64::MAX)));
        let (r, s) = (root.to_path_buf(), seen.clone());
        std::thread::spawn(move || {
            for ctl in listener.incoming().flatten() {
                let (root, seen, manner, left) = (r.clone(), s.clone(), manner.clone(), left.clone());
                std::thread::spawn(move || {
                    let _ = Guest { ctl, root, manner, left, dir: "/".into(), data: None, rest: 0, from: None, z: false }.serve(&seen);
                });
            }
        });
        Self { port, root: root.to_path_buf(), seen }
    }

    pub fn saw(&self, start: &str) -> usize {
        self.seen.lock().unwrap().iter().filter(|c| c.starts_with(start)).count()
    }
}

enum Data {
    Listen(TcpListener),
    Call(String),
}

struct Guest {
    ctl: TcpStream,
    root: PathBuf,
    manner: Manner,
    left: Arc<AtomicU64>,
    dir: String,
    data: Option<Data>,
    rest: u64,
    from: Option<PathBuf>,
    z: bool,
}

impl Guest {
    fn say(&mut self, text: &str) -> std::io::Result<()> {
        self.ctl.write_all(format!("{text}\r\n").as_bytes())
    }

    fn real(&self, path: &str) -> PathBuf {
        let full = if path.starts_with('/') { path.to_string() } else { format!("{}/{path}", self.dir) };
        full.split('/').filter(|p| !matches!(*p, "" | "." | "..")).fold(self.root.clone(), |r, p| r.join(p))
    }

    fn connect(&mut self) -> std::io::Result<TcpStream> {
        match self.data.take() {
            Some(Data::Listen(l)) => Ok(l.accept()?.0),
            Some(Data::Call(addr)) => TcpStream::connect(addr),
            None => Err(std::io::Error::other("no data connection")),
        }
    }

    /// Sends `from` over a data connection; false when it broke off on purpose.
    fn send(&mut self, from: &mut dyn Read) -> std::io::Result<bool> {
        self.say("150 here it comes")?;
        let data = self.connect()?;
        let mut to: Box<dyn Write> = if self.z { Box::new(flate2::write::ZlibEncoder::new(data.try_clone()?, flate2::Compression::fast())) } else { Box::new(data.try_clone()?) };
        let mut buf = [0; 1000];
        loop {
            let n = from.read(&mut buf)?;
            if n == 0 {
                break;
            }
            to.write_all(&buf[..n])?;
            if self.spent(n) {
                let _ = data.shutdown(Shutdown::Both);
                return Ok(false);
            }
        }
        drop(to);
        let _ = data.shutdown(Shutdown::Write);
        self.say("226 done")?;
        Ok(true)
    }

    fn spent(&mut self, n: usize) -> bool {
        if self.manner.break_after.is_none() {
            return false;
        }
        let before = self.left.load(Ordering::SeqCst);
        let now = before.saturating_sub(n as u64);
        self.left.store(if now == 0 { u64::MAX } else { now }, Ordering::SeqCst); // only once
        now == 0
    }

    fn serve(mut self, seen: &Mutex<Vec<String>>) -> std::io::Result<()> {
        self.say("220-test server\r\n 220 in the middle\r\n220 ready")?;
        let mut lines = BufReader::new(self.ctl.try_clone()?).lines();
        let mut user = String::new();
        let mut known = false;
        while let Some(Ok(line)) = lines.next() {
            seen.lock().unwrap().push(line.clone());
            let (cmd, arg) = line.split_once(' ').unwrap_or((&line, ""));
            let old = self.manner.old;
            if !known && !matches!(cmd, "USER" | "PASS" | "FEAT" | "QUIT" | "AUTH") {
                self.say("530 log in first")?;
                continue;
            }
            match cmd {
                "USER" => {
                    user = arg.to_string();
                    self.say("331 password?")?;
                }
                "PASS" => {
                    known = user == "anonymous" || (user == "me" && arg == "secret");
                    self.say(if known { "230 welcome" } else { "530 wrong" })?;
                }
                "FEAT" if old.is_none() => {
                    let z = if self.manner.mode_z { "\r\n MODE Z" } else { "" };
                    self.say(&format!("211-Features\r\n MLST type*;size*;modify*;\r\n UTF8\r\n MFMT\r\n REST STREAM\r\n SIZE{z}\r\n211 end"))?;
                }
                "OPTS" | "TYPE" | "NOOP" => self.say("200 fine")?,
                "MODE" => {
                    self.z = arg == "Z";
                    self.say("200 fine")?;
                }
                "PWD" => {
                    let dir = self.dir.replace('"', "\"\"");
                    self.say(&format!("257 \"{dir}\" is here"))?;
                }
                "CWD" => {
                    if self.real(arg).is_dir() {
                        self.dir = if arg.starts_with('/') { arg.to_string() } else { format!("{}/{arg}", self.dir) };
                        self.say("250 there")?;
                    } else {
                        self.say("550 no such folder")?;
                    }
                }
                "EPSV" if old.is_none() => {
                    let l = TcpListener::bind("127.0.0.1:0")?;
                    let port = l.local_addr()?.port();
                    self.data = Some(Data::Listen(l));
                    self.say(&format!("229 Entering Extended Passive Mode (|||{port}|)"))?;
                }
                "PASV" => {
                    let l = TcpListener::bind("127.0.0.1:0")?;
                    let port = l.local_addr()?.port();
                    self.data = Some(Data::Listen(l));
                    // A private address, as servers behind a router name it.
                    self.say(&format!("227 Entering Passive Mode (10,9,8,7,{},{}).", port >> 8, port & 255))?;
                }
                "PORT" => {
                    let n: Vec<u16> = arg.split(',').map(|p| p.parse().unwrap()).collect();
                    self.data = Some(Data::Call(format!("{}.{}.{}.{}:{}", n[0], n[1], n[2], n[3], n[4] << 8 | n[5])));
                    self.say("200 fine")?;
                }
                "MLSD" if old.is_none() => {
                    let mut text = String::from("type=cdir; .\r\n");
                    for e in fs::read_dir(self.real(""))?.flatten() {
                        let m = e.metadata()?;
                        let ms = m.modified()?.duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
                        let stamp = catamaran_core::ftp::list::to_stamp(ms);
                        text += &format!("type={};size={};modify={stamp}; {}\r\n", if m.is_dir() { "dir" } else { "file" }, m.len(), e.file_name().to_string_lossy());
                    }
                    self.send(&mut text.as_bytes())?;
                }
                "LIST" if arg == "-a" && old == Some("dos") => self.say("550 -a: no such file")?,
                "LIST" => {
                    let mut text = String::from("total 1\r\n");
                    for e in fs::read_dir(self.real(""))?.flatten() {
                        let (m, name) = (e.metadata()?, e.file_name().to_string_lossy().into_owned());
                        text += &if old == Some("dos") {
                            format!("12-01-26  01:05PM {:>12} {name}\r\n", if m.is_dir() { "<DIR>".to_string() } else { m.len().to_string() })
                        } else {
                            format!("{}rw-r--r-- 1 me users {} Dec  1  2025 {name}\r\n", if m.is_dir() { 'd' } else { '-' }, m.len())
                        };
                    }
                    self.send(&mut text.as_bytes())?;
                }
                "SIZE" => match fs::metadata(self.real(arg)) {
                    Ok(m) => self.say(&format!("213 {}", m.len()))?,
                    Err(_) => self.say("550 no such file")?,
                },
                "MFMT" => {
                    let (stamp, name) = arg.split_once(' ').unwrap_or((arg, ""));
                    let ms = catamaran_core::ftp::list::stamp(stamp).unwrap_or(0) as u64;
                    let f = File::options().write(true).open(self.real(name))?;
                    f.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_millis(ms))?;
                    self.say("213 fine")?;
                }
                "REST" if self.manner.no_rest => self.say("502 no")?,
                "REST" => {
                    self.rest = arg.parse().unwrap_or(0);
                    self.say("350 from there")?;
                }
                "RETR" => match File::open(self.real(arg)) {
                    Ok(mut f) if f.metadata()?.is_file() => {
                        f.seek(SeekFrom::Start(std::mem::take(&mut self.rest)))?;
                        if !self.send(&mut f)? {
                            return self.ctl.shutdown(Shutdown::Both);
                        }
                    }
                    _ => self.say("550 no such file")?,
                },
                "STOR" => {
                    let at = std::mem::take(&mut self.rest);
                    let mut f = File::options().create(true).write(true).truncate(at == 0).open(self.real(arg))?;
                    f.seek(SeekFrom::Start(at))?;
                    self.say("150 go on")?;
                    let data = self.connect()?;
                    let mut from: Box<dyn Read> = if self.z { Box::new(flate2::read::ZlibDecoder::new(data)) } else { Box::new(data) };
                    let mut buf = [0; 1000];
                    loop {
                        let n = from.read(&mut buf)?;
                        if n == 0 {
                            break;
                        }
                        f.write_all(&buf[..n])?;
                        if self.spent(n) {
                            return self.ctl.shutdown(Shutdown::Both);
                        }
                    }
                    self.say("226 thanks")?;
                }
                "MKD" => self.did(|g| fs::create_dir(g.real(arg)))?,
                "RMD" => self.did(|g| fs::remove_dir(g.real(arg)))?,
                "DELE" => self.did(|g| fs::remove_file(g.real(arg)))?,
                "RNFR" => {
                    self.from = Some(self.real(arg));
                    self.say("350 to what?")?;
                }
                "RNTO" => self.did(|g| fs::rename(g.from.take().unwrap_or_default(), g.real(arg)))?,
                "QUIT" => {
                    self.say("221 bye")?;
                    break;
                }
                _ => self.say("502 not here")?,
            }
        }
        Ok(())
    }

    fn did(&mut self, work: impl FnOnce(&mut Self) -> std::io::Result<()>) -> std::io::Result<()> {
        let result = work(self);
        self.say(match result {
            Ok(()) => "250 done",
            Err(_) => "550 can't",
        })
    }
}
