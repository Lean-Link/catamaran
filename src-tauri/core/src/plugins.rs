//! Plugins (docs/plugins-design.md): which ones may be loaded, and the talk with the process that
//! loads each (`plugins/host.rs`). Off until the window sends a list with the switch on.

#[cfg(windows)]
pub mod host;
pub(crate) mod packer;
pub mod places;

use crate::file_ops::{ErrorKind, OpError};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::sync::{Mutex, MutexGuard, RwLock};
use std::time::{Duration, Instant, SystemTime};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Wcx,
    Wdx,
    Wlx,
    Wfx,
}

/// A plugin the user added.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Plugin {
    pub path: String,
    pub kind: Kind,
    /// The file as it was when the user added it.
    pub sha256: String,
    /// Of archives (WCX), without a dot, in lower case.
    #[serde(default)]
    pub extensions: Vec<String>,
    #[serde(default)]
    pub pack: bool,
}

#[derive(Default)]
struct Registry {
    on: bool,
    list: Vec<Plugin>,
    /// Starts the host process, and where plugins may keep their settings.
    host: Option<(PathBuf, Vec<String>)>,
    ini: String,
}

static REGISTRY: RwLock<Registry> = RwLock::new(Registry { on: false, list: Vec::new(), host: None, ini: String::new() });

fn registry() -> std::sync::RwLockReadGuard<'static, Registry> {
    REGISTRY.read().unwrap_or_else(|e| e.into_inner())
}

/// Once at the start: the program that becomes the host, and the plugins' settings file.
pub fn set_host(program: PathBuf, args: Vec<String>, ini: &Path) {
    let mut r = REGISTRY.write().unwrap_or_else(|e| e.into_inner());
    (r.host, r.ini) = (Some((program, args)), ini.display().to_string());
}

/// The switch and the list of Options > Plugins. Hosts that are waiting for work end.
pub fn configure(on: bool, list: Vec<Plugin>) {
    let mut r = REGISTRY.write().unwrap_or_else(|e| e.into_inner());
    (r.on, r.list) = (on, list);
    drop(r);
    idle().clear();
}

/// The packer plugin for a file of this name.
pub fn packer_for(archive: &Path) -> Option<Plugin> {
    let ext = archive.extension()?.to_string_lossy().to_lowercase();
    let r = registry();
    r.list.iter().find(|p| r.on && p.kind == Kind::Wcx && p.extensions.contains(&ext)).cloned()
}

/// The Lister plugin for a file: the first that wants its extension, or that wants every file.
pub fn viewer_for(file: &Path) -> Option<Plugin> {
    let ext = file.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let r = registry();
    r.list.iter().find(|p| r.on && p.kind == Kind::Wlx && (p.extensions.is_empty() || p.extensions.contains(&ext))).cloned()
}

fn other(message: impl Into<String>) -> OpError {
    OpError::new(ErrorKind::Other, message)
}

fn name_of(path: &str) -> String {
    Path::new(path).file_name().map_or_else(|| path.into(), |n| n.to_string_lossy().into_owned())
}

pub fn sha256(path: &Path) -> std::io::Result<String> {
    use sha2::Digest;
    let mut hasher = sha2::Sha256::new();
    std::io::copy(&mut std::fs::File::open(path)?, &mut hasher)?;
    Ok(hasher.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// The checksum, read again only when the file's size or date is another one.
fn known_sha256(path: &Path) -> std::io::Result<String> {
    type Seen = HashMap<PathBuf, (u64, SystemTime, String)>;
    static SEEN: Mutex<Option<Seen>> = Mutex::new(None);
    let meta = std::fs::metadata(path)?;
    let now = (meta.len(), meta.modified()?);
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    let seen = seen.get_or_insert_default();
    if let Some((len, time, sum)) = seen.get(path) {
        if (*len, *time) == now {
            return Ok(sum.clone());
        }
    }
    let sum = sha256(path)?;
    seen.insert(path.into(), (now.0, now.1, sum.clone()));
    Ok(sum)
}

/// What a plugin says about itself when the user adds it.
#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Inspected {
    pub kind: Kind,
    pub sha256: String,
    pub info: Value,
}

fn kind_by_name(path: &Path) -> Option<Kind> {
    let ext = path.extension()?.to_string_lossy().to_lowercase();
    Some(match ext.trim_end_matches("64") {
        "wcx" => Kind::Wcx,
        "wdx" => Kind::Wdx,
        "wlx" => Kind::Wlx,
        "wfx" => Kind::Wfx,
        _ => return None,
    })
}

/// Loads a plugin that isn't on the list yet, because the user has just chosen it.
pub fn inspect(path: &Path) -> Result<Inspected, OpError> {
    if !registry().on {
        return Err(other("Plugins are switched off (Options > Plugins)"));
    }
    let kind = kind_by_name(path).ok_or_else(|| other("The name must end in .wcx64, .wfx64, .wlx64 or .wdx64"))?;
    let sum = known_sha256(path).map_err(|e| OpError::io(path, &e))?;
    let (_host, info) = Host::start(path, kind)?;
    Ok(Inspected { kind, sha256: sum, info })
}

/// A running host process with one plugin in it.
pub struct Host {
    child: Child,
    input: ChildStdin,
    lines: Receiver<Value>,
    name: String,
}

/// What to do with an event: go on, answer it, or stop (which ends the process).
pub enum Next {
    On,
    Answer(Value),
    Stop,
}

/// Nobody looks at the events.
pub fn ignore(_: &Value) -> Next {
    Next::On
}

const LOAD_TIME: Duration = Duration::from_secs(20);

impl Host {
    /// Starts one for a plugin on the list; refuses a file that isn't the one the user added.
    pub fn open(path: &str) -> Result<(Self, Value), OpError> {
        let plugin = {
            let r = registry();
            if !r.on {
                return Err(other("Plugins are switched off (Options > Plugins)"));
            }
            r.list.iter().find(|p| p.path.eq_ignore_ascii_case(path)).cloned()
        };
        let plugin = plugin.ok_or_else(|| other(format!("{} isn't among the plugins in Options", name_of(path))))?;
        let file = Path::new(&plugin.path);
        let sum = known_sha256(file).map_err(|e| OpError::io(file, &e))?;
        if sum != plugin.sha256 {
            return Err(other(format!("{} has changed since you added it. If you replaced it yourself, confirm it in Options > Plugins.", name_of(path))));
        }
        Self::start(file, plugin.kind)
    }

    fn start(path: &Path, kind: Kind) -> Result<(Self, Value), OpError> {
        #[cfg(windows)]
        host::check_machine(path).map_err(|e| other(format!("{}: {e}", path.display())))?;
        let (program, args, ini) = {
            let r = registry();
            let (program, args) = r.host.clone().ok_or_else(|| other("Plugins aren't available here"))?;
            (program, args, r.ini.clone())
        };
        let mut command = Command::new(&program);
        command.args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        let mut child = command.spawn().map_err(|e| OpError::io(&program, &e))?;
        let (input, output) = (child.stdin.take().expect("piped"), child.stdout.take().expect("piped"));
        let (tx, lines) = channel();
        std::thread::spawn(move || {
            for line in BufReader::new(output).lines().map_while(Result::ok) {
                if tx.send(serde_json::from_str(&line).unwrap_or(Value::Null)).is_err() {
                    break;
                }
            }
        });
        let mut host = Self { child, input, lines, name: name_of(&path.display().to_string()) };
        let info = host.call(&json!({ "op": "load", "path": path, "kind": kind, "ini": ini }), Some(LOAD_TIME), &mut || false, &mut ignore)?;
        Ok((host, info))
    }

    fn send(&mut self, v: &Value) -> Result<(), OpError> {
        writeln!(self.input, "{v}").and_then(|()| self.input.flush()).map_err(|_| self.gone())
    }

    fn gone(&self) -> OpError {
        other(format!("The plugin {} has crashed", self.name))
    }

    /// Does one request. `limit`: the longest wait for a sign of life; `stop` is asked all the time.
    /// After a stop, a crash or a timeout the process is gone, and later calls fail.
    pub fn call(&mut self, request: &Value, limit: Option<Duration>, stop: &mut dyn FnMut() -> bool, event: &mut dyn FnMut(&Value) -> Next) -> Result<Value, OpError> {
        self.send(request)?;
        let mut since = Instant::now();
        loop {
            match self.lines.recv_timeout(Duration::from_millis(100)) {
                Ok(mut v) => {
                    if let Some(e) = v.get("err").filter(|_| v.get("file").is_none()) {
                        return Err(other(format!("{}: {}", self.name, e.as_str().unwrap_or("error"))));
                    }
                    if let Some(ok) = v.get_mut("ok") {
                        return Ok(ok.take());
                    }
                    match event(&v) {
                        Next::Answer(a) => self.send(&json!({ "answer": a }))?,
                        Next::On if v.get("ask").is_some() => self.send(&json!({ "answer": null }))?,
                        Next::On => {}
                        Next::Stop => {
                            self.end();
                            return Err(other("Cancelled"));
                        }
                    }
                    since = Instant::now();
                }
                Err(RecvTimeoutError::Disconnected) => return Err(self.gone()),
                Err(RecvTimeoutError::Timeout) => {}
            }
            if stop() {
                self.end();
                return Err(other("Cancelled"));
            }
            if limit.is_some_and(|l| since.elapsed() > l) {
                self.end();
                return Err(other(format!("The plugin {} doesn't answer", self.name)));
            }
        }
    }

    fn end(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    pub fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.end();
    }
}

/// Hosts of column plugins, kept for the next rows.
fn idle() -> MutexGuard<'static, HashMap<String, Host>> {
    static MAP: std::sync::OnceLock<Mutex<HashMap<String, Host>>> = std::sync::OnceLock::new();
    MAP.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// Values of a column plugin: for each path, one per field ([index, unit]).
pub fn values(plugin: &str, paths: &[String], fields: &[(i32, i32)]) -> Result<Value, OpError> {
    let mut taken = idle().remove(plugin);
    let ready = taken.as_mut().is_some_and(Host::alive);
    let mut host = match taken {
        Some(h) if ready => h,
        _ => Host::open(plugin)?.0,
    };
    let result = host.call(&json!({ "op": "values", "paths": paths, "fields": fields }), Some(Duration::from_secs(30)), &mut || false, &mut ignore);
    if result.is_ok() && registry().on {
        idle().insert(plugin.into(), host);
    }
    result
}

/// The settings window of a packer plugin; returns when it is closed.
pub fn settings_of(plugin: &str) -> Result<(), OpError> {
    let (mut host, _) = Host::open(plugin)?;
    host.call(&json!({ "op": "configure" }), None, &mut || false, &mut ignore).map(|_| ())
}

/// Shows a file in a window of a Lister plugin. Returns once it is on screen; the process lives as
/// long as its window.
pub fn show(plugin: &str, file: &str, title: &str) -> Result<(), OpError> {
    let (mut host, _) = Host::open(plugin)?;
    let request = json!({ "op": "show", "file": file, "title": title });
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let shown = tx.clone();
        let result = host.call(&request, None, &mut || false, &mut |v| {
            if v.get("shown").is_some() {
                let _ = shown.send(Ok(()));
            }
            Next::On
        });
        let _ = tx.send(result.map(|_| ()));
    });
    rx.recv_timeout(Duration::from_secs(30)).unwrap_or_else(|_| Err(other("The plugin doesn't show the file")))
}
