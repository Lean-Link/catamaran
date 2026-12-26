//! The app's end of the control channel (docs/mcp-server-design.md, "Controlling Catamaran").
//!
//! A named pipe that only the current Windows user can open (`catamaran_core::control`); on
//! macOS and Linux a Unix socket in a folder of the user's own. Each connection is one MCP server. Its first request must be `hello`: the window decides (asks the
//! user, or "always" / "never" from Options > Misc) whether that connection may control
//! Catamaran. Every later request is passed to the window as a `control-request` event and
//! answered when the window calls `control_reply`; src/automation.js does the work with the
//! window's own functions, so a change made this way is the same as one made by hand.

use catamaran_core::control::{pipe_name, ControlError, Request, Response, SCHEMA_FILE};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::sync::{oneshot, watch, Notify};

/// How long the window may take over a request (opening a big folder can take a while).
const ANSWER_WAIT: Duration = Duration::from_secs(20);
/// How long the user has to answer the "allow AI control?" question.
const PERMISSION_WAIT: Duration = Duration::from_secs(180);
/// How long to wait for the window to start listening after the app starts.
const READY_WAIT: Duration = Duration::from_secs(15);
/// Longest request line accepted (a whole options set is a few KB).
const MAX_LINE: usize = 1 << 20;

pub struct ControlState {
    next_id: AtomicU64,
    next_conn: AtomicU64,
    pending: Mutex<HashMap<u64, oneshot::Sender<Result<Value, ControlError>>>>,
    /// Set once the window listens for `control-request` (`control_ready`).
    ready: AtomicBool,
    ready_notify: Notify,
    /// Bumped by `control_disconnect`: every open connection ends.
    kick: watch::Sender<u64>,
}

impl Default for ControlState {
    fn default() -> Self {
        Self {
            next_id: AtomicU64::new(1),
            next_conn: AtomicU64::new(1),
            pending: Mutex::new(HashMap::new()),
            ready: AtomicBool::new(false),
            ready_notify: Notify::new(),
            kick: watch::channel(0).0,
        }
    }
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct WindowRequest<'a> {
    id: u64,
    conn: u64,
    method: &'a str,
    params: &'a Value,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct ConnectionEvent {
    conn: u64,
    /// "allowed" once the user allowed it, "closed" when it ends.
    state: &'static str,
    client: String,
}

// ---------- Commands for the window ----------

/// The window listens for `control-request` now; requests that waited for it go ahead.
#[tauri::command]
pub fn control_ready(state: State<'_, ControlState>) {
    state.ready.store(true, Ordering::SeqCst);
    state.ready_notify.notify_waiters();
}

/// The window's answer to the `control-request` with this `id`.
#[tauri::command]
pub fn control_reply(state: State<'_, ControlState>, id: u64, ok: bool, value: Value) {
    let sender = state.pending.lock().ok().and_then(|mut p| p.remove(&id));
    if let Some(tx) = sender {
        let answer = if ok {
            Ok(value)
        } else {
            let kind = value.get("kind").and_then(Value::as_str).unwrap_or("failed");
            let message = value.get("message").and_then(Value::as_str).unwrap_or("The window couldn't do it");
            Err(ControlError::new(kind, message))
        };
        let _ = tx.send(answer);
    }
}

/// The status bar's "AI control" marker was clicked: every connection ends.
#[tauri::command]
pub fn control_disconnect(state: State<'_, ControlState>) {
    state.kick.send_modify(|g| *g += 1);
}

/// Writes `options-schema.json` (built by the window from its option pages, commands and keys)
/// into the config folder, for the MCP server to check changes while the app is closed.
#[tauri::command]
pub fn control_write_schema(app: AppHandle, schema: Value) -> Result<(), String> {
    let dir = crate::settings::config_dir(&app)?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join(SCHEMA_FILE);
    let text = serde_json::to_string_pretty(&schema).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, &path).map_err(|e| format!("{}: {e}", path.display()))
}

// ---------- Asking the window ----------

/// Passes one request to the window and waits for its answer.
async fn ask_window(app: &AppHandle, conn: u64, method: &str, params: &Value, wait: Duration) -> Result<Value, ControlError> {
    let state = app.state::<ControlState>();
    if !state.ready.load(Ordering::SeqCst) {
        let notified = state.ready_notify.notified();
        if !state.ready.load(Ordering::SeqCst) && tokio::time::timeout(READY_WAIT, notified).await.is_err() {
            return Err(ControlError::new("timeout", "Catamaran's window isn't ready yet; try again in a moment"));
        }
    }
    let id = state.next_id.fetch_add(1, Ordering::SeqCst);
    let (tx, rx) = oneshot::channel();
    if let Ok(mut pending) = state.pending.lock() {
        pending.insert(id, tx);
    }
    let sent = app.emit_to("main", "control-request", WindowRequest { id, conn, method, params });
    let answer = match sent {
        Ok(()) => match tokio::time::timeout(wait, rx).await {
            Ok(Ok(answer)) => answer,
            Ok(Err(_)) => Err(ControlError::new("failed", "The window dropped the request")),
            Err(_) => Err(ControlError::new("timeout", "Catamaran's window didn't answer in time")),
        },
        Err(e) => Err(ControlError::new("failed", e.to_string())),
    };
    if let Ok(mut pending) = state.pending.lock() {
        pending.remove(&id);
    }
    answer
}

/// Answers one request of connection `conn`. `allowed` becomes true after a granted `hello`.
const NOBODY_ANSWERED: &str =
    "Nobody answered Catamaran's \"Allow AI control?\" question in time; ask the user to be at the computer and try again";

async fn answer(app: &AppHandle, conn: u64, allowed: &mut bool, client: &mut String, req: &Request) -> Response {
    if req.method == "hello" {
        *client = req.params.get("client").and_then(Value::as_str).unwrap_or("an AI tool").chars().take(80).collect();
        if !*allowed {
            let params = json!({ "client": client });
            match ask_window(app, conn, "permission", &params, PERMISSION_WAIT).await {
                Ok(v) if v.get("allowed").and_then(Value::as_bool) == Some(true) => {
                    *allowed = true;
                    let _ = app.emit_to("main", "control-connection", ConnectionEvent { conn, state: "allowed", client: client.clone() });
                }
                Ok(v) if v.get("unanswered").and_then(Value::as_bool) == Some(true) => {
                    return Response::err(req.id, "timeout", NOBODY_ANSWERED);
                }
                Ok(_) => {
                    return Response::err(req.id, "not_allowed",
                        "Catamaran's user didn't allow AI control (Configuration > Options > Misc > AI control)");
                }
                Err(e) if e.kind == "timeout" => return Response::err(req.id, "timeout", NOBODY_ANSWERED),
                Err(e) => return Response::err(req.id, &e.kind, e.message),
            }
        }
        let version = app.package_info().version.to_string();
        return Response::ok(req.id, json!({ "app": "Catamaran", "version": version }));
    }
    if !*allowed {
        return Response::err(req.id, "not_allowed", "Say hello first; Catamaran asks its user before it can be controlled");
    }
    // Only `hello` asks the user; a client can't raise the question again by itself.
    if req.method == "permission" {
        return Response::err(req.id, "bad_request", "Unknown request \"permission\"");
    }
    match ask_window(app, conn, &req.method, &req.params, ANSWER_WAIT).await {
        Ok(v) => Response::ok(req.id, v),
        Err(e) => Response::err(req.id, &e.kind, e.message),
    }
}

// ---------- The pipe ----------

/// Starts listening: on the named pipe (Windows) or the Unix socket (macOS, Linux).
pub fn start(app: AppHandle) {
    #[cfg(windows)]
    tauri::async_runtime::spawn(async move {
        if let Err(e) = pipe::serve(app).await {
            eprintln!("control channel stopped: {e}");
        }
    });
    #[cfg(unix)]
    tauri::async_runtime::spawn(async move {
        if let Err(e) = socket::serve(app).await {
            eprintln!("control channel stopped: {e}");
        }
    });
    #[cfg(not(any(windows, unix)))]
    let _ = app;
}

/// One MCP server's connection, whatever carries it: lines of JSON in, lines of JSON out,
/// until it closes or the user disconnects everyone.
async fn connection<S>(app: AppHandle, stream: S)
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Send + 'static,
{
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let state = app.state::<ControlState>();
    let conn = state.next_conn.fetch_add(1, Ordering::SeqCst);
    let mut kicked = state.kick.subscribe();
    let (read, mut write) = tokio::io::split(stream);
    let mut lines = BufReader::new(read);
    let mut allowed = false;
    let mut client = String::new();
    let mut line = String::new();
    loop {
        line.clear();
        let n = tokio::select! {
            n = lines.read_line(&mut line) => n,
            _ = kicked.changed() => break,
        };
        match n {
            Ok(0) | Err(_) => break,
            Ok(_) if line.len() > MAX_LINE => break,
            Ok(_) => {}
        }
        if line.trim().is_empty() {
            continue;
        }
        let response = match serde_json::from_str::<Request>(&line) {
            Ok(req) => answer(&app, conn, &mut allowed, &mut client, &req).await,
            Err(e) => Response::err(0, "bad_request", format!("Not a request: {e}")),
        };
        let Ok(mut text) = serde_json::to_string(&response) else { break };
        text.push('\n');
        if write.write_all(text.as_bytes()).await.is_err() || write.flush().await.is_err() {
            break;
        }
    }
    if allowed {
        let _ = app.emit_to("main", "control-connection", ConnectionEvent { conn, state: "closed", client });
    }
}

/// macOS and Linux: the Unix socket (`catamaran_core::control::socket`), which only this user
/// can open.
#[cfg(unix)]
mod socket {
    use super::*;

    pub async fn serve(app: AppHandle) -> std::io::Result<()> {
        let listener = catamaran_core::control::socket::listen(std::path::Path::new(&pipe_name()))?;
        listener.set_nonblocking(true)?;
        let listener = tokio::net::UnixListener::from_std(listener)?;
        loop {
            let (stream, _) = listener.accept().await?;
            let app = app.clone();
            tauri::async_runtime::spawn(async move { connection(app, stream).await });
        }
    }
}

#[cfg(windows)]
mod pipe {
    use super::*;
    use std::io;
    use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};

    pub async fn serve(app: AppHandle) -> io::Result<()> {
        let name = pipe_name();
        // The first instance must be ours: if another program already holds the name, stop
        // rather than share it.
        let mut server = create(&name, true)?;
        loop {
            server.connect().await?;
            let connected = server;
            server = create(&name, false)?;
            let app = app.clone();
            tauri::async_runtime::spawn(async move { connection(app, connected).await });
        }
    }

    fn create(name: &str, first: bool) -> io::Result<NamedPipeServer> {
        let mut options = ServerOptions::new();
        options.first_pipe_instance(first).reject_remote_clients(true);
        let mut sd = security::UserOnly::new()?;
        // SAFETY: the attributes and the descriptor they point to live until the call returns,
        // and CreateNamedPipeW copies the descriptor.
        unsafe { options.create_with_security_attributes_raw(name, sd.attributes()) }
    }

    /// A security descriptor that lets only the current user open the pipe.
    mod security {
        use std::ffi::c_void;
        use std::io;
        use windows_sys::Win32::Foundation::{CloseHandle, LocalFree, HANDLE};
        use windows_sys::Win32::Security::Authorization::{
            ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
        };
        use windows_sys::Win32::Security::{GetTokenInformation, TokenUser, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER};
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

        pub struct UserOnly {
            descriptor: PSECURITY_DESCRIPTOR,
            attributes: SECURITY_ATTRIBUTES,
        }

        impl UserOnly {
            pub fn new() -> io::Result<Self> {
                let sid = current_user_sid()?;
                // Protected DACL with one entry: full access for this user. Nobody else, not
                // even other users on this PC, can connect.
                let sddl: Vec<u16> = format!("D:P(A;;GA;;;{sid})").encode_utf16().chain(Some(0)).collect();
                let mut descriptor: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
                // SAFETY: `sddl` is NUL-terminated; `descriptor` receives a LocalAlloc'd block.
                let ok = unsafe {
                    ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl.as_ptr(), SDDL_REVISION_1, &mut descriptor, std::ptr::null_mut())
                };
                if ok == 0 {
                    return Err(io::Error::last_os_error());
                }
                let attributes = SECURITY_ATTRIBUTES {
                    nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
                    lpSecurityDescriptor: descriptor,
                    bInheritHandle: 0,
                };
                Ok(Self { descriptor, attributes })
            }

            pub fn attributes(&mut self) -> *mut c_void {
                &mut self.attributes as *mut SECURITY_ATTRIBUTES as *mut c_void
            }
        }

        impl Drop for UserOnly {
            fn drop(&mut self) {
                // SAFETY: allocated by ConvertStringSecurityDescriptorToSecurityDescriptorW.
                unsafe { LocalFree(self.descriptor) };
            }
        }

        fn current_user_sid() -> io::Result<String> {
            let mut token: HANDLE = std::ptr::null_mut();
            // SAFETY: plain Win32 calls with out-pointers to locals; the token is closed below.
            unsafe {
                if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
                    return Err(io::Error::last_os_error());
                }
                let mut len = 0u32;
                GetTokenInformation(token, TokenUser, std::ptr::null_mut(), 0, &mut len);
                let mut buf = vec![0u64; (len as usize).div_ceil(8).max(1)];
                let ok = GetTokenInformation(token, TokenUser, buf.as_mut_ptr() as *mut c_void, len, &mut len);
                CloseHandle(token);
                if ok == 0 {
                    return Err(io::Error::last_os_error());
                }
                let user = &*(buf.as_ptr() as *const TOKEN_USER);
                let mut text: *mut u16 = std::ptr::null_mut();
                if ConvertSidToStringSidW(user.User.Sid, &mut text) == 0 {
                    return Err(io::Error::last_os_error());
                }
                let mut n = 0;
                while *text.add(n) != 0 {
                    n += 1;
                }
                let sid = String::from_utf16_lossy(std::slice::from_raw_parts(text, n));
                LocalFree(text as *mut c_void);
                Ok(sid)
            }
        }
    }
}
