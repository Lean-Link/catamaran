//! The control channel between the MCP server (`catamaran-mcp`) and the running app
//! (docs/mcp-server-design.md, "Controlling Catamaran").
//!
//! The app listens on a named pipe that only the current user can open. Each message is one line
//! of JSON: a [`Request`] from the server, a [`Response`] from the app with the same `id`. The
//! first request of a connection is `hello`; the app answers it only after the user allowed the
//! connection (or always allows), and refuses everything else until then.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The file the app writes into its config folder at every start: the options, commands and
/// built-in keys of the installed version, so the server can check changes while the app is
/// closed.
pub const SCHEMA_FILE: &str = "options-schema.json";

/// Where the app listens for the current user. Windows: the named pipe
/// `\\.\pipe\catamaran-control-<user name>`. macOS and Linux: the path of a Unix socket
/// ([`socket_path_for`]).
pub fn pipe_name() -> String {
    let user = std::env::var("USERNAME").or_else(|_| std::env::var("USER")).unwrap_or_default();
    if cfg!(windows) {
        pipe_name_for(&user)
    } else {
        socket_path_for(std::env::var("XDG_RUNTIME_DIR").ok().as_deref(), std::env::var("TMPDIR").ok().as_deref(), &user)
    }
}

/// The Unix socket's path: `<runtime folder>/catamaran/control.sock` where the system gives each
/// user a private runtime folder (`XDG_RUNTIME_DIR`, Linux); else
/// `<temporary folder>/catamaran-<user>/control.sock` (macOS' `TMPDIR` is per user; `/tmp` is
/// the last resort). [`socket::listen`] makes the folder private to the user either way.
pub fn socket_path_for(runtime_dir: Option<&str>, tmp_dir: Option<&str>, user: &str) -> String {
    let absolute = |dir: &&str| dir.starts_with('/');
    if let Some(dir) = runtime_dir.filter(absolute) {
        return format!("{}/catamaran/control.sock", dir.trim_end_matches('/'));
    }
    let tag: String = user.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
    let tag = if tag.is_empty() { "user" } else { tag.as_str() };
    let tmp = tmp_dir.filter(absolute).map_or("/tmp", |dir| dir.trim_end_matches('/'));
    format!("{tmp}/catamaran-{tag}/control.sock")
}

/// macOS and Linux: the app's listening end of the control channel, a Unix socket that only
/// the current user can open.
#[cfg(unix)]
pub mod socket {
    use std::fs;
    use std::io;
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::Path;

    /// Listens at `path`. Its folder is made for the user alone (mode 700) and must be the
    /// user's own real folder: in `/tmp` someone else could have made it first. A socket left
    /// behind by a run that ended badly is replaced; one that another Catamaran answers on is
    /// left alone (`AddrInUse`), as the Windows pipe refuses a second first instance.
    pub fn listen(path: &Path) -> io::Result<UnixListener> {
        let dir = path.parent().filter(|d| !d.as_os_str().is_empty()).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "the socket needs a folder"))?;
        fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
        let meta = fs::symlink_metadata(dir)?;
        // SAFETY: geteuid has no arguments and can't fail.
        let me = unsafe { libc::geteuid() };
        if !meta.is_dir() || meta.uid() != me {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "the socket's folder isn't this user's own"));
        }
        if meta.mode() & 0o077 != 0 {
            fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
        }
        if UnixStream::connect(path).is_ok() {
            return Err(io::Error::new(io::ErrorKind::AddrInUse, "another Catamaran already listens here"));
        }
        match fs::remove_file(path) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        let listener = UnixListener::bind(path)?;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
        Ok(listener)
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::io::{BufRead, BufReader, Write};

        #[test]
        fn the_socket_is_private_single_and_replaces_a_stale_one() {
            let dir = std::env::temp_dir().join(format!("catamaran-socket-test-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            let path = dir.join("inner").join("control.sock");
            let listener = listen(&path).unwrap();
            assert_eq!(fs::metadata(path.parent().unwrap()).unwrap().mode() & 0o777, 0o700);
            assert_eq!(fs::metadata(&path).unwrap().mode() & 0o777, 0o600);
            // A line goes through.
            let mut client = UnixStream::connect(&path).unwrap();
            client.write_all(b"hello\n").unwrap();
            let (server, _) = listener.accept().unwrap();
            let mut line = String::new();
            BufReader::new(server).read_line(&mut line).unwrap();
            assert_eq!(line, "hello\n");
            // While it listens, a second one is refused and the first keeps working.
            assert_eq!(listen(&path).unwrap_err().kind(), io::ErrorKind::AddrInUse);
            assert!(UnixStream::connect(&path).is_ok());
            // After it is gone its file is still there: the next start takes the place.
            drop(listener);
            assert!(path.exists());
            let again = listen(&path).unwrap();
            assert!(UnixStream::connect(&path).is_ok());
            drop(again);
            // A folder that others could enter is closed.
            fs::set_permissions(path.parent().unwrap(), fs::Permissions::from_mode(0o755)).unwrap();
            let _closed = listen(&path).unwrap();
            assert_eq!(fs::metadata(path.parent().unwrap()).unwrap().mode() & 0o777, 0o700);
            // A link in the folder's place is refused.
            let link = dir.join("link");
            std::os::unix::fs::symlink(path.parent().unwrap(), &link).unwrap();
            assert_eq!(listen(&link.join("control.sock")).unwrap_err().kind(), io::ErrorKind::PermissionDenied);
            fs::remove_dir_all(&dir).unwrap();
        }
    }
}

/// The pipe name for `user`; characters outside letters, digits, `-` and `_` become `_`.
pub fn pipe_name_for(user: &str) -> String {
    let tag: String = user
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    let tag = if tag.is_empty() { "user".to_string() } else { tag };
    format!(r"\\.\pipe\catamaran-control-{tag}")
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Request {
    pub id: u64,
    pub method: String,
    #[serde(default)]
    pub params: Value,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Response {
    pub id: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<ControlError>,
}

impl Response {
    pub fn ok(id: u64, result: Value) -> Self {
        Self { id, result: Some(result), error: None }
    }

    pub fn err(id: u64, kind: &str, message: impl Into<String>) -> Self {
        Self { id, result: None, error: Some(ControlError::new(kind, message)) }
    }
}

/// Why a request failed. `kind` is one of: `not_allowed` (the user didn't allow AI control),
/// `timeout` (the window didn't answer), `bad_request`, `invalid` (a value the options refuse),
/// `failed`, and on the server's side `not_running`.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct ControlError {
    pub kind: String,
    pub message: String,
}

impl ControlError {
    pub fn new(kind: &str, message: impl Into<String>) -> Self {
        Self { kind: kind.to_string(), message: message.into() }
    }
}

impl std::fmt::Display for ControlError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn pipe_names_are_per_user_and_safe() {
        assert_eq!(pipe_name_for("Robin"), r"\\.\pipe\catamaran-control-Robin");
        assert_eq!(pipe_name_for("a b\\c"), r"\\.\pipe\catamaran-control-a_b_c");
        assert_eq!(pipe_name_for(""), r"\\.\pipe\catamaran-control-user");
    }

    #[test]
    fn socket_paths_lie_in_a_per_user_folder() {
        assert_eq!(socket_path_for(Some("/run/user/1000"), Some("/tmp"), "me"), "/run/user/1000/catamaran/control.sock");
        assert_eq!(socket_path_for(Some("/run/user/1000/"), None, "me"), "/run/user/1000/catamaran/control.sock");
        assert_eq!(socket_path_for(None, Some("/var/folders/ab/T/"), "Ana Maria"), "/var/folders/ab/T/catamaran-Ana_Maria/control.sock");
        assert_eq!(socket_path_for(None, None, "me"), "/tmp/catamaran-me/control.sock");
        assert_eq!(socket_path_for(Some(""), Some("relative"), ""), "/tmp/catamaran-user/control.sock");
        assert_eq!(socket_path_for(Some("not/absolute"), None, "a/../b"), "/tmp/catamaran-a____b/control.sock");
    }

    #[test]
    fn messages_are_one_json_object_each() {
        let req: Request = serde_json::from_str(r#"{"id":3,"method":"options.get"}"#).unwrap();
        assert_eq!(req.params, Value::Null);
        let ok = serde_json::to_string(&Response::ok(3, json!({"a": 1}))).unwrap();
        assert_eq!(ok, r#"{"id":3,"result":{"a":1}}"#);
        let err = serde_json::to_string(&Response::err(4, "timeout", "no answer")).unwrap();
        assert_eq!(err, r#"{"id":4,"error":{"kind":"timeout","message":"no answer"}}"#);
    }
}
