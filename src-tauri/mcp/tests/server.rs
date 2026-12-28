//! Runs catamaran-mcp as an MCP client would (a child process over stdio) and calls its tools:
//! with Catamaran closed (settings.toml and options-schema.json in a scratch config folder), and
//! with a fake Catamaran window on a scratch control pipe.

use rmcp::model::{CallToolRequestParams, CallToolResult, GetPromptRequestParams};
use rmcp::service::RunningService;
use rmcp::transport::{ConfigureCommandExt, TokioChildProcess};
use rmcp::{RoleClient, ServiceExt};
use serde_json::{json, Map, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

static NEXT: AtomicU32 = AtomicU32::new(0);

fn unique(name: &str) -> String {
    format!("{name}-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed))
}

fn schema() -> Value {
    json!({
        "version": "test",
        "options": [
            { "path": "layout.status", "label": "Status bar", "page": "Layout", "pageId": "layout", "group": "Screen layout", "type": "bool", "default": true },
            { "path": "font.size", "label": "Window font size", "page": "Font", "pageId": "font", "group": "Font", "type": "number", "min": 8, "max": 24, "step": 0.5, "unit": "px", "default": 11.5 }
        ],
        "planned": [],
        "commands": [
            { "id": "hotlist", "title": "Directory hotlist", "key": "Ctrl+D", "dialog": true, "runnable": true },
            { "id": "sync", "title": "Synchronize directories", "key": "", "runnable": false, "notRunnableWhy": "changes files" }
        ],
        "builtinKeys": [{ "keys": "Ctrl+D", "what": "Directory hotlist" }],
        "menus": [],
        "defaults": { "buttonBar": ["hotlist"], "buttonBar2": [] }
    })
}

fn config_dir(settings: Option<&str>) -> PathBuf {
    let dir = std::env::temp_dir().join(unique("catamaran-mcp-test"));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("options-schema.json"), schema().to_string()).unwrap();
    if let Some(text) = settings {
        std::fs::write(dir.join("settings.toml"), text).unwrap();
    }
    dir
}

async fn start(dir: &PathBuf, pipe: &str, extra: &[&str]) -> RunningService<RoleClient, ()> {
    let exe = env!("CARGO_BIN_EXE_catamaran-mcp");
    let cmd = tokio::process::Command::new(exe).configure(|c| {
        c.arg("--config-dir").arg(dir).arg("--pipe").arg(pipe).args(extra);
    });
    ().serve(TokioChildProcess::new(cmd).unwrap()).await.expect("server starts")
}

async fn call(client: &RunningService<RoleClient, ()>, tool: &str, args: Value) -> CallToolResult {
    let args: Map<String, Value> = args.as_object().cloned().unwrap_or_default();
    client.call_tool(CallToolRequestParams::new(tool.to_string()).with_arguments(args)).await.expect(tool)
}

fn body(r: &CallToolResult) -> &Value {
    r.structured_content.as_ref().expect("structured result")
}

/// A scratch control channel for a stand-in window: a named pipe on Windows; on macOS and
/// Linux the app's own Unix socket (`catamaran_core::control::socket`). `listen` gives the
/// name for `--pipe`; `accept` waits for the server to connect.
#[cfg(windows)]
mod channel {
    use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};

    pub fn listen(name: &str) -> (String, NamedPipeServer) {
        let pipe = format!(r"\\.\pipe\{name}");
        let server = ServerOptions::new().first_pipe_instance(true).create(&pipe).unwrap();
        (pipe, server)
    }

    pub async fn accept(server: NamedPipeServer) -> NamedPipeServer {
        server.connect().await.unwrap();
        server
    }
}

#[cfg(unix)]
mod channel {
    use tokio::net::{UnixListener, UnixStream};

    pub fn listen(name: &str) -> (String, UnixListener) {
        let path = std::env::temp_dir().join(name).join("control.sock");
        let listener = catamaran_core::control::socket::listen(&path).unwrap();
        listener.set_nonblocking(true).unwrap();
        (path.display().to_string(), UnixListener::from_std(listener).unwrap())
    }

    pub async fn accept(server: UnixListener) -> UnixStream {
        server.accept().await.unwrap().0
    }
}

fn no_pipe() -> String {
    format!(r"\\.\pipe\{}", unique("catamaran-test-none"))
}

#[tokio::test]
async fn with_catamaran_closed_options_go_into_settings_toml() {
    let dir = config_dir(None);
    let client = start(&dir, &no_pipe(), &[]).await;

    let tools: Vec<String> = client.list_all_tools().await.unwrap().into_iter().map(|t| t.name.to_string()).collect();
    for name in ["ui_find", "options_set", "shortcuts_set", "panel_go", "command_run", "hotlist_add"] {
        assert!(tools.contains(&name.to_string()), "{name} missing from {tools:?}");
    }

    let r = call(&client, "options_set", json!({ "changes": { "layout.status": "off", "font.size": "13px" } })).await;
    assert_ne!(r.is_error, Some(true), "{:?}", body(&r));
    let text = std::fs::read_to_string(dir.join("settings.toml")).unwrap();
    assert!(text.contains("status = false"), "{text}");
    assert!(text.contains("size = 13"), "{text}");

    // Refused values change nothing and say why.
    let r = call(&client, "options_set", json!({ "changes": { "font.size": 99, "layout.status": true } })).await;
    assert_eq!(r.is_error, Some(true));
    assert!(body(&r)["problems"][0].as_str().unwrap().contains("between 8 and 24"), "{:?}", body(&r));
    assert!(std::fs::read_to_string(dir.join("settings.toml")).unwrap().contains("status = false"));

    // A dry run reports what the key replaces and writes nothing.
    let r = call(&client, "shortcuts_set", json!({ "keys": { "ctrl+d": "sync" }, "dry_run": true })).await;
    let change = &body(&r)["wouldChange"][0];
    assert_eq!(change["key"], "Ctrl+D");
    assert!(change["overridesBuiltin"].to_string().contains("hotlist"), "{change}");
    assert!(!std::fs::read_to_string(dir.join("settings.toml")).unwrap().contains("[keys]"));

    let r = call(&client, "ui_find", json!({ "query": "where is the status bar" })).await;
    assert_eq!(body(&r)["hits"][0]["name"], "Status bar");
    assert_eq!(body(&r)["hits"][0]["current"], false);

    // Window tools need the window.
    let r = call(&client, "panel_go", json!({ "path": "C:\\" })).await;
    assert_eq!(r.is_error, Some(true));
    assert_eq!(body(&r)["kind"], "not_running");

    let prompt = client.get_prompt(GetPromptRequestParams::new("recommend_shortcuts")).await.unwrap();
    assert!(format!("{:?}", prompt.messages).contains("shortcuts_list"));

    client.cancel().await.ok();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn read_only_lists_no_tool_that_changes_anything() {
    let dir = config_dir(None);
    let client = start(&dir, &no_pipe(), &["--read-only"]).await;
    let tools: Vec<String> = client.list_all_tools().await.unwrap().into_iter().map(|t| t.name.to_string()).collect();
    assert!(tools.contains(&"options_get".to_string()));
    for name in ["options_set", "shortcuts_set", "command_run", "panel_go", "app_open"] {
        assert!(!tools.contains(&name.to_string()), "{name} listed with --read-only");
    }
    client.cancel().await.ok();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn when_its_user_said_never_settings_stay_untouched() {
    let dir = config_dir(Some("[automation]\nallow = \"never\"\n"));
    let client = start(&dir, &no_pipe(), &[]).await;
    let r = call(&client, "options_set", json!({ "changes": { "layout.status": false } })).await;
    assert_eq!(r.is_error, Some(true));
    assert_eq!(body(&r)["kind"], "not_allowed");
    assert!(!std::fs::read_to_string(dir.join("settings.toml")).unwrap().contains("status"));
    client.cancel().await.ok();
    let _ = std::fs::remove_dir_all(dir);
}

/// A stand-in for the Catamaran window: answers hello, snapshot and apply on a scratch pipe and
/// hands each request it got to the test.
#[tokio::test]
async fn with_catamaran_running_changes_go_to_its_window() {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    let (pipe, server) = channel::listen(&unique("catamaran-test"));
    let (seen_tx, mut seen) = tokio::sync::mpsc::unbounded_channel::<Value>();
    tokio::spawn(async move {
        let (read, mut write) = tokio::io::split(channel::accept(server).await);
        let mut lines = BufReader::new(read).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            let req: Value = serde_json::from_str(&line).unwrap();
            let result = match req["method"].as_str().unwrap() {
                "hello" => json!({ "app": "Catamaran" }),
                "snapshot" => json!({ "schema": schema(), "state": { "layout": { "status": true }, "hotlist": [] } }),
                "apply" => json!({ "ok": true }),
                "panel.go" => json!({ "side": "left", "path": req["params"]["path"] }),
                _ => Value::Null,
            };
            seen_tx.send(req.clone()).unwrap();
            let reply = json!({ "id": req["id"], "result": result }).to_string() + "\n";
            write.write_all(reply.as_bytes()).await.unwrap();
        }
    });

    let dir = config_dir(None);
    let client = start(&dir, &pipe, &["--client-name", "the test"]).await;

    let r = call(&client, "options_set", json!({ "changes": { "layout.status": false } })).await;
    assert_ne!(r.is_error, Some(true), "{:?}", body(&r));
    let hello = seen.recv().await.unwrap();
    assert_eq!(hello["method"], "hello");
    assert_eq!(hello["params"]["client"], "the test");
    assert_eq!(seen.recv().await.unwrap()["method"], "snapshot");
    let apply = seen.recv().await.unwrap();
    assert_eq!(apply["method"], "apply");
    assert_eq!(apply["params"]["set"], json!({ "layout.status": false }));
    assert!(apply["params"]["summary"].as_str().unwrap().contains("Status bar off"), "{apply}");
    assert!(!dir.join("settings.toml").exists(), "the running window saves its own settings");

    let r = call(&client, "panel_go", json!({ "path": "C:\\Windows", "side": "left" })).await;
    assert_eq!(body(&r)["path"], "C:\\Windows");
    let go = seen.recv().await.unwrap();
    assert_eq!(go["method"], "panel.go");

    client.cancel().await.ok();
    let _ = std::fs::remove_dir_all(dir);
}

// ---------- File tools (phase 2b): the binary with --root <scratch folder> ----------

/// A scratch folder for the file tools: `root` (given with --root) and `outside` next to it.
struct Scratch {
    base: PathBuf,
    root: PathBuf,
    outside: PathBuf,
}

impl Scratch {
    fn new() -> Scratch {
        // macOS reaches its temporary folder through a link (/var is /private/var), and the
        // server names every path as it really is: so do the tests.
        let tmp = if cfg!(windows) { std::env::temp_dir() } else { std::env::temp_dir().canonicalize().unwrap() };
        let base = tmp.join(unique("catamaran-mcp-files"));
        let (root, outside) = (base.join("root"), base.join("outside"));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("secret.txt"), "not for the tools").unwrap();
        Scratch { base, root, outside }
    }

    fn at(&self, rel: &str) -> String {
        self.root.join(rel).display().to_string()
    }

    fn write(&self, rel: &str, text: &str) {
        let p = self.root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    fn read(&self, rel: &str) -> String {
        std::fs::read_to_string(self.root.join(rel)).unwrap()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

async fn start_files(s: &Scratch, extra: &[&str]) -> RunningService<RoleClient, ()> {
    let root = s.root.display().to_string();
    let mut args = vec!["--root", root.as_str()];
    args.extend_from_slice(extra);
    start(&config_dir(None), &no_pipe(), &args).await
}

async fn tool_names(client: &RunningService<RoleClient, ()>) -> Vec<String> {
    client.list_all_tools().await.unwrap().into_iter().map(|t| t.name.to_string()).collect()
}

#[tokio::test]
async fn file_tools_are_listed_only_with_roots() {
    // No --root, and this client shares no roots: only the app tools.
    let client = start(&config_dir(None), &no_pipe(), &[]).await;
    let tools = tool_names(&client).await;
    assert!(tools.contains(&"ui_find".to_string()));
    assert!(!tools.contains(&"list_dir".to_string()), "{tools:?}");
    client.cancel().await.ok();

    let s = Scratch::new();
    let client = start_files(&s, &[]).await;
    let tools = tool_names(&client).await;
    for name in ["ui_find", "list_dir", "search", "read_text", "copy", "move", "delete", "pack", "sync_apply", "operation_status"] {
        assert!(tools.contains(&name.to_string()), "{name} missing from {tools:?}");
    }
    for never in ["run_command", "open_terminal", "edit_file", "open_path", "exit_app", "open_devtools", "set_volume_label"] {
        assert!(!tools.contains(&never.to_string()), "{never} must never be offered");
    }
    let r = call(&client, "allowed_folders", json!({})).await;
    assert_eq!(body(&r)["roots"].as_array().unwrap().len(), 1);
    client.cancel().await.ok();

    let client = start_files(&s, &["--no-app-tools"]).await;
    let tools = tool_names(&client).await;
    assert!(tools.contains(&"list_dir".to_string()) && !tools.contains(&"ui_find".to_string()), "{tools:?}");
    client.cancel().await.ok();

    let client = start_files(&s, &["--no-file-tools"]).await;
    let tools = tool_names(&client).await;
    assert!(!tools.contains(&"list_dir".to_string()) && tools.contains(&"ui_find".to_string()), "{tools:?}");
    client.cancel().await.ok();
}

#[tokio::test]
async fn read_only_hides_file_tools_that_write() {
    let s = Scratch::new();
    s.write("a.txt", "one\ntwo\nthree\n");
    let client = start_files(&s, &["--read-only"]).await;
    let tools = tool_names(&client).await;
    for name in ["list_dir", "search", "read_text", "read_bytes", "find_in_file", "compare_files", "sync_scan", "list_archive"] {
        assert!(tools.contains(&name.to_string()), "{name} missing from {tools:?}");
    }
    for name in ["create_folder", "create_file", "rename", "copy", "move", "delete", "pack", "unpack", "archive_add", "archive_delete", "set_attributes", "set_comment", "sync_apply"] {
        assert!(!tools.contains(&name.to_string()), "{name} listed with --read-only");
    }
    // Reading still works.
    let r = call(&client, "read_text", json!({ "path": s.at("a.txt"), "line": 2, "count": 1 })).await;
    assert_ne!(r.is_error, Some(true), "{:?}", body(&r));
    assert_eq!(body(&r)["lines"][0]["text"], "two");
    assert_eq!(body(&r)["lines"][0]["line"], 2);
    client.cancel().await.ok();
}

#[tokio::test]
async fn paths_outside_the_roots_are_refused() {
    let s = Scratch::new();
    s.write("in.txt", "inside");
    let client = start_files(&s, &[]).await;
    let secret = s.outside.join("secret.txt").display().to_string();
    let sneaky = s.root.join("..").join("outside").join("secret.txt").display().to_string();

    for (tool, args) in [
        ("list_dir", json!({ "path": s.outside.display().to_string() })),
        ("read_text", json!({ "path": secret })),
        ("read_text", json!({ "path": sneaky })),
        ("read_text", json!({ "path": "in.txt" })),
        ("copy", json!({ "sources": [s.at("in.txt")], "dest_dir": s.outside.display().to_string() })),
        ("copy", json!({ "sources": [secret], "dest_dir": s.root.display().to_string() })),
        ("delete", json!({ "paths": [secret] })),
        ("delete", json!({ "paths": [s.root.display().to_string()] })),
    ] {
        let r = call(&client, tool, args.clone()).await;
        assert_eq!(r.is_error, Some(true), "{tool} {args} was allowed: {:?}", body(&r));
    }
    // A refusal says where a path with ".." really leads.
    let r = call(&client, "read_text", json!({ "path": sneaky })).await;
    let why = body(&r)["message"].as_str().unwrap().to_string();
    assert!(why.contains(&format!("(that is {secret})")), "{why}");
    // A junction inside the root that leads outside it: refused too, and deleting it is refused
    // rather than reaching what it points to.
    #[cfg(windows)]
    {
        let link = s.root.join("way-out");
        let made = std::process::Command::new("cmd").arg("/c").arg("mklink").arg("/J").arg(&link).arg(&s.outside).output().unwrap();
        assert!(made.status.success(), "{made:?}");
        let through = link.join("secret.txt").display().to_string();
        for (tool, args) in [
            ("read_text", json!({ "path": through })),
            ("list_dir", json!({ "path": link.display().to_string() })),
            ("delete", json!({ "paths": [link.display().to_string()] })),
        ] {
            let r = call(&client, tool, args.clone()).await;
            assert_eq!(r.is_error, Some(true), "{tool} {args} was allowed: {:?}", body(&r));
        }
        let _ = std::fs::remove_dir(&link);
    }
    assert!(s.outside.join("secret.txt").exists());
    assert!(!s.outside.join("in.txt").exists());
    assert!(!s.root.join("secret.txt").exists());
    assert!(s.root.exists());

    // Inside is fine, and listing a root shows no way up.
    let r = call(&client, "list_dir", json!({ "path": s.root.display().to_string() })).await;
    assert_ne!(r.is_error, Some(true), "{:?}", body(&r));
    // `name` is the whole name, as the other tools expect it at the end of a path.
    assert_eq!(body(&r)["entries"][0]["name"], "in.txt");
    assert_eq!(body(&r)["entries"][0]["stem"], "in");
    assert_eq!(body(&r)["parent"], Value::Null);
    client.cancel().await.ok();
}

#[tokio::test]
async fn comments_in_the_file_tools() {
    let s = Scratch::new();
    s.write("src/a.txt", "a");
    s.write("src/b.txt", "b");
    s.write("dest/x.txt", "x");
    let client = start_files(&s, &[]).await;
    let comment_of = |r: &CallToolResult, key: &str, name: &str| {
        body(r)[key].as_array().unwrap().iter().find(|e| e["name"].as_str().unwrap().ends_with(name)).unwrap()["comment"].clone()
    };
    let r = call(&client, "set_comment", json!({ "path": s.at("src/a.txt"), "comment": "Minutes of May" })).await;
    assert_ne!(r.is_error, Some(true), "{:?}", body(&r));
    let r = call(&client, "list_dir", json!({ "path": s.at("src") })).await;
    assert_eq!(comment_of(&r, "entries", "a.txt"), "Minutes of May");
    assert_eq!(comment_of(&r, "entries", "b.txt"), Value::Null);
    let r = call(&client, "search", json!({ "path": s.root.display().to_string(), "comment": "minutes" })).await;
    assert_eq!(body(&r)["found"], 1, "{:?}", body(&r));
    assert_eq!(comment_of(&r, "hits", "a.txt"), "Minutes of May");

    // Comments go along with copy, rename and move.
    let r = call(&client, "copy", json!({ "sources": [s.at("src/a.txt")], "dest_dir": s.at("dest") })).await;
    assert_ne!(r.is_error, Some(true), "{:?}", body(&r));
    call(&client, "rename", json!({ "path": s.at("dest/a.txt"), "new_name": "c.txt" })).await;
    let r = call(&client, "list_dir", json!({ "path": s.at("dest") })).await;
    assert_eq!(comment_of(&r, "entries", "c.txt"), "Minutes of May");

    // An empty comment removes it; the allowed folder itself and missing items are refused.
    call(&client, "set_comment", json!({ "path": s.at("dest/c.txt"), "comment": "" })).await;
    let r = call(&client, "list_dir", json!({ "path": s.at("dest") })).await;
    assert_eq!(comment_of(&r, "entries", "c.txt"), Value::Null);
    for path in [s.root.display().to_string(), s.at("src/none.txt"), s.outside.join("secret.txt").display().to_string()] {
        let r = call(&client, "set_comment", json!({ "path": path, "comment": "x" })).await;
        assert_eq!(r.is_error, Some(true), "{path}");
    }
    client.cancel().await.ok();
}

#[tokio::test]
async fn copy_follows_on_conflict() {
    let s = Scratch::new();
    s.write("src/a.txt", "new a");
    s.write("src/b.txt", "new b");
    s.write("dest/a.txt", "old a");
    let client = start_files(&s, &[]).await;
    let copy = |on_conflict: Option<&str>, sources: &[&str]| {
        let mut args = json!({ "sources": sources.iter().map(|r| s.at(r)).collect::<Vec<_>>(), "dest_dir": s.at("dest") });
        if let Some(c) = on_conflict {
            args["on_conflict"] = json!(c);
        }
        args
    };

    // Default: skip, the existing file stays, and the result says so plainly.
    let r = call(&client, "copy", copy(None, &["src/a.txt"])).await;
    assert_ne!(r.is_error, Some(true), "{:?}", body(&r));
    assert_eq!(body(&r)["skipped"], 1);
    assert!(body(&r)["notFullyDone"][0].as_str().unwrap().ends_with("a.txt"), "{:?}", body(&r));
    assert!(body(&r).get("incomplete").is_none());
    assert!(format!("{:?}", r.content).contains("already in the target and kept"), "{:?}", r.content);
    assert_eq!(s.read("dest/a.txt"), "old a");

    // overwrite_older: the target is newer than the source, so it stays.
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(3600);
    std::fs::File::options().write(true).open(s.root.join("dest/a.txt")).unwrap().set_modified(later).unwrap();
    let r = call(&client, "copy", copy(Some("overwrite_older"), &["src/a.txt"])).await;
    assert_eq!(body(&r)["skipped"], 1, "{:?}", body(&r));
    assert_eq!(s.read("dest/a.txt"), "old a");

    // fail: b is copied, then it stops at a's clash and says where.
    let r = call(&client, "copy", copy(Some("fail"), &["src/b.txt", "src/a.txt"])).await;
    assert_ne!(r.is_error, Some(true), "{:?}", body(&r));
    assert!(body(&r)["stoppedAtConflict"]["target"].as_str().unwrap().ends_with("a.txt"), "{:?}", body(&r));
    assert_eq!(s.read("dest/b.txt"), "new b");
    assert_eq!(s.read("dest/a.txt"), "old a");

    // overwrite: replaced.
    let r = call(&client, "copy", copy(Some("overwrite"), &["src/a.txt"])).await;
    assert_eq!(body(&r)["files"], 1, "{:?}", body(&r));
    assert_eq!(s.read("dest/a.txt"), "new a");

    // Not a policy: refused before anything happens.
    let r = call(&client, "copy", copy(Some("ask"), &["src/a.txt"])).await;
    assert_eq!(r.is_error, Some(true));

    // Move keeps clashes the same way: the source stays when the target is kept.
    s.write("src/c.txt", "c");
    s.write("dest/c.txt", "old c");
    let r = call(&client, "move", copy(None, &["src/c.txt"])).await;
    assert_eq!(body(&r)["skipped"], 1, "{:?}", body(&r));
    assert!(s.root.join("src/c.txt").exists());
    client.cancel().await.ok();
}

#[cfg(windows)]
#[tokio::test]
async fn delete_goes_to_the_recycle_bin() {
    let s = Scratch::new();
    let name = format!("{}.txt", unique("catamaran-mcp-recycle"));
    s.write(&name, "bin me");
    s.write("keep.txt", "keep");
    let client = start_files(&s, &[]).await;

    // Permanent delete is off unless the server was started with --allow-permanent-delete.
    let r = call(&client, "delete", json!({ "paths": [s.at("keep.txt")], "permanent": true })).await;
    assert_eq!(r.is_error, Some(true));
    assert_eq!(body(&r)["kind"], "notAllowed");
    assert!(s.root.join("keep.txt").exists());

    let r = call(&client, "delete", json!({ "paths": [s.at(&name)] })).await;
    assert_ne!(r.is_error, Some(true), "{:?}", body(&r));
    assert_eq!(body(&r)["recycleBin"], true);
    assert_eq!(body(&r)["files"], 1);
    assert!(!s.root.join(&name).exists());

    // It is in the Recycle Bin; take it out again so the test leaves nothing behind.
    let binned: Vec<_> = trash::os_limited::list().unwrap().into_iter().filter(|i| i.name == *name).collect();
    assert_eq!(binned.len(), 1, "{name} not found in the Recycle Bin");
    trash::os_limited::purge_all(binned).unwrap();
    client.cancel().await.ok();

    // With the option, permanent works.
    let client = start_files(&s, &["--allow-permanent-delete"]).await;
    let r = call(&client, "delete", json!({ "paths": [s.at("keep.txt")], "permanent": true })).await;
    assert_eq!(body(&r)["recycleBin"], false, "{:?}", body(&r));
    assert!(!s.root.join("keep.txt").exists());
    client.cancel().await.ok();
}

/// A client that hands every progress notification to the test.
#[derive(Clone)]
struct ProgressWatcher(tokio::sync::mpsc::UnboundedSender<rmcp::model::ProgressNotificationParam>);

impl rmcp::ClientHandler for ProgressWatcher {
    async fn on_progress(&self, params: rmcp::model::ProgressNotificationParam, _: rmcp::service::NotificationContext<RoleClient>) {
        let _ = self.0.send(params);
    }
}

#[tokio::test]
async fn a_cancelled_copy_stops_and_keeps_its_partial_summary() {
    use rmcp::model::{CallToolRequest, ClientRequest};
    use rmcp::service::PeerRequestOptions;

    let s = Scratch::new();
    // Enough files that the copy still runs when the cancel arrives. Linux copies 2000 small
    // files in less than the 100 ms before the first progress report.
    const FILES: usize = if cfg!(windows) { 2000 } else { 20_000 };
    let block = vec![b'x'; 16 * 1024];
    std::fs::create_dir_all(s.root.join("big")).unwrap();
    for i in 0..FILES {
        std::fs::write(s.root.join("big").join(format!("f{i:05}.bin")), &block).unwrap();
    }
    std::fs::create_dir_all(s.root.join("dest")).unwrap();

    let (tx, mut progress) = tokio::sync::mpsc::unbounded_channel();
    let exe = env!("CARGO_BIN_EXE_catamaran-mcp");
    let dir = config_dir(None);
    let cmd = tokio::process::Command::new(exe).configure(|c| {
        c.arg("--config-dir").arg(&dir).arg("--pipe").arg(no_pipe()).arg("--root").arg(&s.root);
    });
    let client = ProgressWatcher(tx).serve(TokioChildProcess::new(cmd).unwrap()).await.expect("server starts");

    let args: Map<String, Value> = json!({ "sources": [s.at("big")], "dest_dir": s.at("dest") }).as_object().cloned().unwrap();
    let request = ClientRequest::CallToolRequest(CallToolRequest::new(CallToolRequestParams::new("copy").with_arguments(args)));
    let handle = client.peer().send_cancellable_request(request, PeerRequestOptions::no_options()).await.unwrap();

    // Progress arrives while it runs (at most every 100 ms).
    let first = match tokio::time::timeout(std::time::Duration::from_secs(60), progress.recv()).await {
        Ok(first) => first.unwrap(),
        Err(_) => {
            let r = client.call_tool(CallToolRequestParams::new("operation_status")).await.unwrap();
            panic!("no progress within 60 s; the operation's state: {:?}", r.structured_content);
        }
    };
    assert!(first.message.unwrap_or_default().contains("files"));

    // A second operation that changes files waits its turn: busy.
    let r = client
        .call_tool(CallToolRequestParams::new("copy").with_arguments(json!({ "sources": [s.at("big")], "dest_dir": s.at("dest") }).as_object().cloned().unwrap()))
        .await
        .unwrap();
    assert_eq!(r.structured_content.as_ref().unwrap()["kind"], "busy", "{r:?}");

    handle.cancel(Some("test".into())).await.unwrap();

    // The protocol drops the reply to a cancelled request; operation_status has the summary.
    let mut status = Value::Null;
    for _ in 0..600 {
        let r = client.call_tool(CallToolRequestParams::new("operation_status")).await.unwrap();
        status = r.structured_content.unwrap();
        if status["running"] == false {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert_eq!(status["tool"], "copy", "{status}");
    assert_eq!(status["running"], false, "{status}");
    assert_eq!(status["result"]["cancelled"], true, "{status}");
    let copied = status["result"]["files"].as_u64().unwrap();
    assert!(copied > 0 && (copied as usize) < FILES, "copied {copied} of {FILES}");
    assert!(status["result"]["notFullyDone"][0].as_str().unwrap().ends_with("big"), "{status}");
    let on_disk = std::fs::read_dir(s.root.join("dest").join("big")).unwrap().count();
    assert!(on_disk < FILES, "{on_disk} files on disk");

    client.cancel().await.ok();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn space_map_says_what_takes_the_space() {
    let s = Scratch::new();
    s.write("videos/film.bin", &"x".repeat(6000));
    s.write("videos/clips/a.bin", &"x".repeat(900));
    s.write("docs/big.txt", &"x".repeat(2000));
    s.write("docs/small.txt", "hi");
    s.write("top.bin", &"x".repeat(1000));
    let client = start_files(&s, &[]).await;

    let r = call(&client, "space_map", json!({ "path": s.at("") })).await;
    let b = body(&r);
    assert_ne!(r.is_error, Some(true), "{b:?}");
    assert_eq!((b["bytes"].as_u64(), b["files"].as_u64(), b["dirs"].as_u64()), (Some(9902), Some(5), Some(3)), "{b:?}");
    assert_eq!(b["complete"], true);
    assert_eq!(b["timedOut"], false);
    let items: Vec<(&str, u64, bool)> = b["items"].as_array().unwrap().iter()
        .map(|i| (i["name"].as_str().unwrap(), i["size"].as_u64().unwrap(), i["isDir"].as_bool().unwrap())).collect();
    assert_eq!(items, [("videos", 6900, true), ("docs", 2002, true), ("top.bin", 1000, false)]);
    assert_eq!(b["items"][0]["files"], 2);
    assert_eq!(b["items"][0]["path"], s.at("videos"));
    assert!((b["items"][0]["share"].as_f64().unwrap() - 0.6968).abs() < 0.0002, "{b:?}");
    assert_eq!(b["moreItems"]["count"], 0);
    let files: Vec<&str> = b["biggestFiles"].as_array().unwrap().iter().map(|f| f["path"].as_str().unwrap()).collect();
    assert_eq!(files.len(), 5);
    assert_eq!(files[0], s.at("videos/film.bin").replace('/', std::path::MAIN_SEPARATOR_STR));
    assert_eq!(b["biggestFiles"][0]["size"], 6000);
    assert!(format!("{:?}", r.content).contains("biggest: videos"), "{:?}", r.content);

    // Caps: the items beyond max_items are summed up; one folder down by calling it again.
    let r = call(&client, "space_map", json!({ "path": s.at("videos"), "max_items": 1, "max_files": 0 })).await;
    let b = body(&r);
    assert_eq!(b["items"].as_array().unwrap().len(), 1);
    assert_eq!(b["items"][0]["name"], "film.bin");
    assert_eq!((b["moreItems"]["count"].as_u64(), b["moreItems"]["bytes"].as_u64()), (Some(1), Some(900)));
    assert_eq!(b["biggestFiles"].as_array().unwrap().len(), 0);

    // Outside the root, and a folder that isn't there.
    let outside = s.root.parent().unwrap().display().to_string();
    let r = call(&client, "space_map", json!({ "path": outside })).await;
    assert_eq!(body(&r)["kind"], "path");
    let r = call(&client, "space_map", json!({ "path": s.at("nope") })).await;
    assert_eq!(r.is_error, Some(true), "{:?}", body(&r));
}

#[tokio::test]
async fn read_search_pack_and_sync_work_inside_the_root() {
    let s = Scratch::new();
    s.write("docs/readme.md", "Hello Catamaran\nsecond line\n");
    s.write("docs/notes.txt", "nothing here\n");
    s.write("mirror/readme.md", "old\n");
    let client = start_files(&s, &[]).await;

    let r = call(&client, "search", json!({ "path": s.at("docs"), "text": "catamaran" })).await;
    assert_eq!(body(&r)["found"], 1, "{:?}", body(&r));
    let hit = &body(&r)["hits"][0];
    assert!(hit["path"].as_str().unwrap().ends_with("readme.md"));
    assert_eq!(hit["name"], "readme.md");
    assert_eq!(hit["match"]["line"], 1, "{hit}");
    assert_eq!(hit["match"]["lineText"], "Hello Catamaran");

    let r = call(&client, "find_in_file", json!({ "path": s.at("docs/readme.md"), "text": "second" })).await;
    assert_eq!(body(&r)["line"], 2, "{:?}", body(&r));
    assert_eq!(body(&r)["offset"], 16);

    let r = call(&client, "read_bytes", json!({ "path": s.at("docs/readme.md"), "length": 5, "format": "base64" })).await;
    assert_eq!(body(&r)["data"], "SGVsbG8=");

    let r = call(&client, "pack", json!({ "sources": [s.at("docs")], "dest": s.at("docs.zip") })).await;
    assert_ne!(r.is_error, Some(true), "{:?}", body(&r));
    let r = call(&client, "pack", json!({ "sources": [s.at("docs")], "dest": s.at("docs.zip") })).await;
    assert_eq!(body(&r)["kind"], "exists");
    let r = call(&client, "list_archive", json!({ "archive": s.at("docs.zip"), "folder": "docs" })).await;
    assert_eq!(body(&r)["total"], 2, "{:?}", body(&r));
    // The top level is only the folder; the result says there is more, and recursive shows it.
    let r = call(&client, "list_archive", json!({ "archive": s.at("docs.zip") })).await;
    assert_eq!(body(&r)["total"], 1, "{:?}", body(&r));
    assert!(format!("{:?}", r.content).contains("recursive"), "{:?}", r.content);
    let r = call(&client, "list_archive", json!({ "archive": s.at("docs.zip"), "recursive": true })).await;
    let paths: Vec<&str> = body(&r)["entries"].as_array().unwrap().iter().map(|e| e["path"].as_str().unwrap()).collect();
    assert_eq!(paths, ["docs", "docs/notes.txt", "docs/readme.md"], "{:?}", body(&r));
    let r = call(&client, "test_archive", json!({ "archive": s.at("docs.zip") })).await;
    assert_eq!(body(&r)["ok"], true, "{:?}", body(&r));

    let r = call(&client, "sync_scan", json!({ "left": s.at("docs"), "right": s.at("mirror") })).await;
    let rows = body(&r)["rows"].as_array().unwrap().clone();
    let actions: Vec<Value> = rows.iter().filter(|r| r["action"] != "none").map(|r| json!({ "rel": r["rel"], "action": r["action"] })).collect();
    assert!(!actions.is_empty(), "{rows:?}");
    let r = call(&client, "sync_apply", json!({ "left": s.at("docs"), "right": s.at("mirror"), "actions": actions })).await;
    assert_ne!(r.is_error, Some(true), "{:?}", body(&r));
    assert!(s.root.join("mirror/notes.txt").exists());

    let r = call(&client, "create_folder", json!({ "parent": s.at(""), "name": "a\\b" })).await;
    assert_ne!(r.is_error, Some(true), "{:?}", body(&r));
    assert!(s.root.join("a").join("b").is_dir());
    let r = call(&client, "rename", json!({ "path": s.at("a"), "new_name": "z" })).await;
    assert_ne!(r.is_error, Some(true), "{:?}", body(&r));
    assert!(s.root.join("z").join("b").is_dir());
    client.cancel().await.ok();
}

#[tokio::test]
async fn a_folder_is_summed_up_with_its_biggest_items() {
    let s = Scratch::new();
    s.write("big/deep/a.bin", &"x".repeat(6000));
    s.write("big/b.bin", &"x".repeat(4000));
    s.write("small/c.txt", "0123456789");
    s.write("top.dat", &"x".repeat(5000));
    let root = s.root.display().to_string();
    let client = start(&config_dir(None), &no_pipe(), &["--root", &root, "--read-only"]).await;
    assert!(tool_names(&client).await.contains(&"folder_summary".to_string()), "a read-only server still has it");

    let r = call(&client, "folder_summary", json!({ "path": root, "top": 2 })).await;
    assert_ne!(r.is_error, Some(true), "{:?}", body(&r));
    let b = body(&r);
    assert_eq!((b["files"].as_u64(), b["folders"].as_u64(), b["bytes"].as_u64(), b["partial"].as_bool()), (Some(4), Some(3), Some(15010), Some(false)));
    let items: Vec<(&str, u64, bool)> = b["items"].as_array().unwrap().iter().map(|i| (i["name"].as_str().unwrap(), i["size"].as_u64().unwrap(), i["dir"].as_bool().unwrap())).collect();
    assert_eq!(items, [("big", 10000, true), ("top.dat", 5000, false)]);
    assert_eq!((b["more"].as_u64(), b["moreBytes"].as_u64()), (Some(1), Some(10)));

    // Outside the allowed folders: refused, nothing is read.
    let r = call(&client, "folder_summary", json!({ "path": s.outside.display().to_string() })).await;
    assert_eq!(r.is_error, Some(true));
    assert_eq!(body(&r)["kind"], "path");
}

#[tokio::test]
async fn the_journal_lists_and_undoes_what_was_done_inside_the_roots() {
    use catamaran_core::journal::{self, Journal, Kind};
    let s = Scratch::new();
    s.write("src/a.txt", "new a");
    s.write("dest/a.txt", "old a");
    let config = config_dir(None);
    let root = s.root.display().to_string();
    let client = start(&config, &no_pipe(), &["--root", &root]).await;
    let names = tool_names(&client).await;
    assert!(names.contains(&"journal_list".to_string()) && names.contains(&"journal_undo".to_string()), "{names:?}");

    // A copy over an existing file, a new folder and a rename: three entries, each with its id.
    let r = call(&client, "copy", json!({ "sources": [s.at("src/a.txt")], "dest_dir": s.at("dest"), "on_conflict": "overwrite" })).await;
    assert_ne!(r.is_error, Some(true), "{:?}", body(&r));
    let copy_id = body(&r)["journalEntry"].as_u64().expect("the copy's journal entry");
    assert_eq!(s.read("dest/a.txt"), "new a");
    let r = call(&client, "create_folder", json!({ "parent": root, "name": "made" })).await;
    assert_ne!(r.is_error, Some(true), "{:?}", body(&r));
    let r = call(&client, "rename", json!({ "path": s.at("src/a.txt"), "new_name": "b.txt" })).await;
    assert_ne!(r.is_error, Some(true), "{:?}", body(&r));

    // Something the user did in the window, outside the roots: not this client's business.
    let window = Journal::open(&config);
    let mut rec = window.recorder();
    journal::make_file(&s.outside, "theirs.txt", &mut rec).unwrap();
    let outside_id = window.add(Kind::NewFile, "window", "theirs.txt".into(), &s.outside.display().to_string(), 1, rec, None).unwrap();

    let list = call(&client, "journal_list", json!({})).await;
    assert_ne!(list.is_error, Some(true), "{:?}", body(&list));
    let entries = body(&list)["entries"].as_array().unwrap();
    let kinds: Vec<&str> = entries.iter().map(|e| e["kind"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["rename", "newFolder", "copy"], "{entries:?}");
    assert!(entries.iter().all(|e| e["who"].as_str().unwrap().starts_with("mcp")), "{entries:?}");
    assert_eq!(body(&list)["outsideAllowedFolders"], 1);
    assert!(!body(&list).to_string().contains("theirs.txt"));

    // That entry can't be undone from here, and nothing happens to its file.
    let r = call(&client, "journal_undo", json!({ "id": outside_id })).await;
    assert_eq!(r.is_error, Some(true));
    assert_eq!(body(&r)["kind"], "denied", "{:?}", body(&r));
    assert!(s.outside.join("theirs.txt").exists());
    let r = call(&client, "journal_undo", json!({ "id": 12345 })).await;
    assert_eq!(body(&r)["kind"], "notFound", "{:?}", body(&r));

    // Undoing the copy removes it and brings the replaced file back.
    let r = call(&client, "journal_undo", json!({ "id": copy_id })).await;
    assert_ne!(r.is_error, Some(true), "{:?}", body(&r));
    assert_eq!((body(&r)["undone"].as_u64(), body(&r)["left"].as_u64()), (Some(1), Some(0)), "{:?}", body(&r));
    assert_eq!(s.read("dest/a.txt"), "old a");
    let r = call(&client, "journal_undo", json!({ "id": copy_id })).await;
    assert_eq!(r.is_error, Some(true), "a second undo is refused: {:?}", body(&r));
    client.cancel().await.ok();

    // --read-only: the list stays, undo is gone.
    let client = start(&config, &no_pipe(), &["--root", &root, "--read-only"]).await;
    let names = tool_names(&client).await;
    assert!(names.contains(&"journal_list".to_string()) && !names.contains(&"journal_undo".to_string()), "{names:?}");
    client.cancel().await.ok();
    let _ = std::fs::remove_dir_all(&config);
}

/// plan_propose: a plan that can't run is refused with its reasons and never reaches the window;
/// one that can is handed to the window as it is, with the allowed folders, and changes nothing.
#[tokio::test]
async fn a_plan_is_checked_then_shown_in_the_window_and_changes_nothing() {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    let (pipe, server) = channel::listen(&unique("catamaran-test-plan"));
    let (seen_tx, mut seen) = tokio::sync::mpsc::unbounded_channel::<Value>();
    tokio::spawn(async move {
        let (read, mut write) = tokio::io::split(channel::accept(server).await);
        let mut lines = BufReader::new(read).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            let req: Value = serde_json::from_str(&line).unwrap();
            let result = match req["method"].as_str().unwrap() {
                "hello" => json!({ "app": "Catamaran" }),
                "plan.show" => json!({ "shown": true, "id": 7, "steps": req["params"]["ops"].as_array().unwrap().len() }),
                "plan.status" => json!({ "state": "shown", "id": 7 }),
                _ => Value::Null,
            };
            seen_tx.send(req.clone()).unwrap();
            let reply = json!({ "id": req["id"], "result": result }).to_string() + "\n";
            write.write_all(reply.as_bytes()).await.unwrap();
        }
    });

    let s = Scratch::new();
    s.write("2019-a.jpg", "a");
    s.write("2021-b.jpg", "b");
    s.write("there/2019-a.jpg", "in the way");
    let root = s.root.display().to_string();
    let client = start(&config_dir(None), &pipe, &["--root", &root, "--client-name", "the test"]).await;

    // Refused: a target that exists, a source that doesn't, a path outside the allowed folder,
    // a step without its paths and a step that is no step.
    let bad = json!({ "title": "Bad", "steps": [
        { "op": "move", "from": s.at("2019-a.jpg"), "to": s.at("there/2019-a.jpg") },
        { "op": "delete", "path": s.at("nothing.jpg") },
        { "op": "move", "from": s.at("2021-b.jpg"), "to": s.outside.join("b.jpg").display().to_string() },
        { "op": "copy", "from": s.at("2021-b.jpg") },
        { "op": "shred", "path": s.at("2021-b.jpg") },
    ] });
    let r = call(&client, "plan_propose", bad).await;
    assert_eq!(r.is_error, Some(true));
    assert_eq!(body(&r)["kind"], "plan");
    let steps: Vec<u64> = body(&r)["problems"].as_array().unwrap().iter().map(|p| p["step"].as_u64().unwrap()).collect();
    assert_eq!(steps, [3, 4, 5], "the path and shape problems come first: {:?}", body(&r));
    let bad = json!({ "title": "Bad", "steps": [
        { "op": "move", "from": s.at("2019-a.jpg"), "to": s.at("there/2019-a.jpg") },
        { "op": "delete", "path": s.at("nothing.jpg") },
    ] });
    let r = call(&client, "plan_propose", bad).await;
    assert_eq!(r.is_error, Some(true));
    let text = body(&r)["message"].as_str().unwrap();
    assert!(text.contains("already exists") && text.contains("doesn't exist") && text.contains("Nothing was changed"), "{text}");

    // Shown: the window gets the plan and the allowed folders.
    let good = json!({ "title": "Sort by year", "steps": [
        { "op": "move", "from": s.at("2019-a.jpg"), "to": s.at("2019/a.jpg") },
        { "op": "move", "from": s.at("2021-b.jpg"), "to": s.at("2021/b.jpg") },
        { "op": "new_folder", "path": s.at("empty") },
        { "op": "rename", "path": s.at("there"), "new_name": "kept" },
    ] });
    let r = call(&client, "plan_propose", good).await;
    assert_ne!(r.is_error, Some(true), "{:?}", body(&r));
    assert_eq!(body(&r)["shown"], true);
    assert_eq!(seen.recv().await.unwrap()["method"], "hello");
    let show = seen.recv().await.unwrap();
    assert_eq!(show["method"], "plan.show", "the refused plans never reached the window");
    assert_eq!(show["params"]["title"], "Sort by year");
    assert_eq!(show["params"]["roots"], json!([root]));
    assert_eq!(show["params"]["ops"][0], json!({ "op": "move", "from": s.at("2019-a.jpg"), "to": s.root.join("2019").join("a.jpg").display().to_string() }));
    assert_eq!(show["params"]["ops"][3], json!({ "op": "rename", "path": s.at("there"), "newName": "kept" }));
    let r = call(&client, "plan_status", json!({})).await;
    assert_eq!(body(&r)["state"], "shown");

    // Nothing on disk has changed, and there is no tool that applies a plan.
    assert!(s.root.join("2019-a.jpg").exists() && s.root.join("2021-b.jpg").exists() && !s.root.join("2019").exists() && !s.root.join("empty").exists());
    let names = tool_names(&client).await;
    assert!(names.iter().all(|n| !n.contains("apply") || n == "sync_apply"), "{names:?}");
    client.cancel().await.ok();

    // Without Catamaran: said plainly. With --read-only: no proposing.
    let client = start(&config_dir(None), &no_pipe(), &["--root", &root]).await;
    let r = call(&client, "plan_propose", json!({ "title": "Sort", "steps": [{ "op": "new_folder", "path": s.at("x") }] })).await;
    assert_eq!(body(&r)["kind"], "not_running", "{:?}", body(&r));
    assert_eq!(body(&call(&client, "plan_status", json!({})).await)["state"], "none");
    client.cancel().await.ok();
    let client = start(&config_dir(None), &no_pipe(), &["--root", &root, "--read-only"]).await;
    let names = tool_names(&client).await;
    assert!(!names.contains(&"plan_propose".to_string()) && names.contains(&"plan_status".to_string()), "{names:?}");
    client.cancel().await.ok();
}
