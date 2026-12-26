//! The MCP tools and prompt (docs/mcp-server-design.md, "App tools").
//!
//! Settings tools (options, shortcuts, button bars, hotlist) take a snapshot (schema + settings)
//! from the running window or, when Catamaran is closed, from its config folder; check the change
//! in `model`; and write it back through `store`. Window tools (panels, commands, status) need
//! the running window. Every result is structured JSON; a refused change is a tool error with the
//! reasons, so the model can correct itself.

use crate::files::FILE_WRITE_TOOLS;
use crate::model::{self, Change};
use crate::roots::Roots;
use crate::store::{Snapshot, Store};
use catamaran_core::control::ControlError;
use catamaran_core::file_ops::OpState;
use rmcp::handler::server::router::prompt::PromptRouter;
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::tool::ToolCallContext;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ListToolsResult, PaginatedRequestParams, PromptMessage, Role,
    ServerCapabilities, ServerConfig,
};
use rmcp::service::{NotificationContext, RequestContext};
use rmcp::{prompt, prompt_handler, prompt_router, schemars, tool, tool_handler, tool_router, ErrorData, Peer, RoleServer, ServerHandler};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub struct Config {
    pub read_only: bool,
    pub app_path: Option<PathBuf>,
    /// `--no-app-tools` / `--no-file-tools` turn these off.
    pub app_tools: bool,
    pub file_tools: bool,
    /// `--allow-permanent-delete`: `delete` may take `permanent: true`.
    pub allow_permanent_delete: bool,
    /// `--max-entries`: cap for listings, search hits and result rows.
    pub max_entries: usize,
}

#[derive(Clone)]
pub struct Catamaran {
    store: Arc<Store>,
    pub(crate) config: Arc<Config>,
    /// The folders the file tools may touch.
    pub(crate) roots: Arc<Roots>,
    /// One file operation at a time, as in the window.
    pub(crate) ops: Arc<OpState>,
    /// The running or last file operation, for `operation_status`.
    pub(crate) status: Arc<Mutex<Value>>,
    /// Names of the file tools: listed only while there are roots.
    file_tools: Arc<HashSet<String>>,
    /// The client's roots were asked for (once; again on roots/list_changed).
    roots_asked: Arc<AtomicBool>,
    tool_router: ToolRouter<Self>,
    prompt_router: PromptRouter<Self>,
}

/// Tools that change something; `--read-only` leaves them out.
const WRITE_TOOLS: &[&str] = &[
    "app_open", "options_set", "options_undo", "options_reset", "button_bar_set", "shortcuts_set", "shortcuts_reset",
    "command_run", "panel_go", "panel_select", "panel_view", "hotlist_add", "hotlist_remove",
];

pub(crate) type ToolResult = Result<CallToolResult, ErrorData>;

fn done(value: Value) -> ToolResult {
    let value = if value.is_object() { value } else { json!({ "result": value }) };
    Ok(CallToolResult::structured(value))
}

pub(crate) fn failed(e: ControlError) -> ToolResult {
    let hint = match e.kind.as_str() {
        "not_running" => "Start Catamaran with app_open, or change options while it is closed (options_set, shortcuts_set work then too).",
        "not_allowed" => "Ask the user to allow AI control in Catamaran (the question in its window, or Configuration > Options > Misc > AI control).",
        "timeout" if e.message.contains("Allow AI control") => "Catamaran asks its user before AI control starts; the next call asks again.",
        "timeout" => "The window may be busy with a dialog; ask the user to close it and try again.",
        "busy" => "Ask the user to close the open dialog in Catamaran, then try again.",
        "refused" => "Tell the user to do this in Catamaran themselves.",
        _ => "",
    };
    Ok(CallToolResult::structured_error(json!({ "kind": e.kind, "message": e.message, "hint": hint })))
}

fn refused(problems: Vec<String>) -> ToolResult {
    Ok(CallToolResult::structured_error(json!({ "kind": "invalid", "message": "Nothing was changed", "problems": problems })))
}

fn summary_of(changes: &[Change]) -> String {
    let parts: Vec<String> = changes
        .iter()
        .take(4)
        .map(|c| match (&c.before, &c.after) {
            (_, Value::Bool(true)) => format!("{} on", c.label),
            (_, Value::Bool(false)) => format!("{} off", c.label),
            (b, a) => format!("{} {} → {}", c.label, short(b), short(a)),
        })
        .collect();
    let more = changes.len().saturating_sub(4);
    parts.join(", ") + &if more > 0 { format!(" and {more} more") } else { String::new() }
}

fn short(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => "default".into(),
        other => other.to_string(),
    }
}

/// For dry runs: where the change would go.
fn mode_note(live: bool) -> &'static str {
    if live {
        "Nothing changed yet. Catamaran is running: without dry_run this applies in its window at once, with an Undo note."
    } else {
        "Nothing changed yet. Catamaran is closed: without dry_run this is written to settings.toml and applies at the next start."
    }
}

// ---------- Parameters ----------

#[derive(Deserialize, schemars::JsonSchema)]
pub struct AppOpenParams {
    /// Folder for the left panel.
    pub left: Option<String>,
    /// Folder for the right panel (defaults to `left` when only that is given).
    pub right: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct FindParams {
    /// What to look for, in plain words: "status bar", "hotlist", "font size", "dark mode".
    pub query: String,
    /// Most hits to return (default 12).
    pub limit: Option<usize>,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct DescribeParams {
    /// Options page id or title ("layout", "Display", "font"); all pages when left out.
    pub page: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct GetParams {
    /// Settings paths ("layout.status", "font.size"); every option when left out.
    pub paths: Option<Vec<String>>,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct SetParams {
    /// Settings path → new value, e.g. {"layout.status": false, "font.size": 13,
    /// "colors.mode": "dark"}. Choices may be given by value or by label.
    pub changes: Map<String, Value>,
    /// Only check and report before → after; change nothing.
    pub dry_run: Option<bool>,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct ResetParams {
    /// Settings paths to put back to their defaults.
    pub paths: Option<Vec<String>>,
    /// Or every option of this Options page.
    pub page: Option<String>,
    /// Only report; change nothing.
    pub dry_run: Option<bool>,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct BarParams {
    /// "horizontal" (the main button bar, default) or "vertical" (button bar 2, between the panels).
    pub bar: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct BarSetParams {
    /// "horizontal" (default) or "vertical".
    pub bar: Option<String>,
    /// Command ids in order (commands_list), "-" for a separator; ["default"] puts the default bar back.
    pub items: Vec<String>,
    pub dry_run: Option<bool>,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct KeysSetParams {
    /// Key combination → command id, e.g. {"Ctrl+Shift+S": "sync", "Alt+H": "hidden"}. "" switches
    /// the key off; null removes the user's own key so its built-in meaning comes back. Keys are
    /// written like "Ctrl+Alt+Shift+Key" (any case; Up, PgDn, Esc, Win are understood).
    pub keys: Map<String, Value>,
    /// Only check and report what each key would replace; change nothing.
    pub dry_run: Option<bool>,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct KeysResetParams {
    /// Keys whose user shortcut to remove; all of the user's own shortcuts when left out.
    pub keys: Option<Vec<String>>,
    pub dry_run: Option<bool>,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct CommandParams {
    /// Command id from commands_list (e.g. "reread", "swap", "hidden", "brief", "search").
    pub id: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct GoParams {
    /// Folder to open, or a hotlist entry's name (its last folder name).
    pub path: String,
    /// "left", "right", "active" (default) or "other".
    pub side: Option<String>,
    /// Put the cursor on this file or folder name.
    pub select: Option<String>,
    /// Open it in a new tab instead of the current one.
    pub new_tab: Option<bool>,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct SelectParams {
    /// "left", "right", "active" (default) or "other".
    pub side: Option<String>,
    /// Name to put the cursor on.
    pub cursor: Option<String>,
    /// Names to mark (Insert).
    pub mark: Option<Vec<String>>,
    /// Names to unmark.
    pub unmark: Option<Vec<String>>,
    /// Unmark everything first.
    pub clear: Option<bool>,
    /// Make this panel the active one.
    pub focus: Option<bool>,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct ViewParams {
    /// "left", "right", "active" (default) or "other".
    pub side: Option<String>,
    /// The name of one of the user's custom view modes (a view, sort order, filter and colours in one).
    pub mode: Option<String>,
    /// "brief", "full", "comments" (names with their descript.ion comments), "custom" (one of the user's column sets), "thumbs" (thumbnails) or "tree".
    pub view: Option<String>,
    /// With view "custom": the name of the column set (default: the one last used, else the first).
    pub column_set: Option<String>,
    /// Sort column: "name", "ext", "time" (date and time), "size", "comment" or "none".
    pub sort: Option<String>,
    /// Sort descending.
    pub descending: Option<bool>,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct HotlistParams {
    /// Folder path (to add), or the path or name of an entry (to remove).
    pub path: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct RecommendParams {
    /// What the user wants from their shortcuts, e.g. "like Windows Explorer", "one key per view mode".
    pub goal: Option<String>,
}

// ---------- Tools ----------

#[tool_router]
impl Catamaran {
    pub fn new(store: Store, config: Config, roots: Roots) -> Self {
        let mut tool_router = ToolRouter::new();
        if config.app_tools {
            tool_router.merge(Self::tool_router());
        }
        let file_router = Self::file_router();
        let file_tools: HashSet<String> = file_router.list_all().into_iter().map(|t| t.name.to_string()).collect();
        if config.file_tools {
            tool_router.merge(file_router);
        }
        if config.read_only {
            for name in WRITE_TOOLS.iter().chain(FILE_WRITE_TOOLS) {
                tool_router.remove_route(name);
            }
        }
        Self {
            store: Arc::new(store),
            config: Arc::new(config),
            roots: Arc::new(roots),
            ops: Arc::new(OpState::default()),
            status: Arc::new(Mutex::new(Value::Null)),
            file_tools: Arc::new(file_tools),
            roots_asked: Arc::new(AtomicBool::new(false)),
            tool_router,
            prompt_router: Self::prompt_router(),
        }
    }

    /// Without `--root`, the file tools use the client's roots: asked for once, and again when
    /// the client says they changed (`force`). Returns whether they changed. (MCP marks roots as
    /// deprecated by SEP-2577; `--root` is the lasting way.)
    #[allow(deprecated)]
    async fn client_roots(&self, peer: &Peer<RoleServer>, force: bool) -> bool {
        if self.roots.is_fixed() || !self.config.file_tools {
            return false;
        }
        if self.roots_asked.swap(true, Ordering::SeqCst) && !force {
            return false;
        }
        if !peer.peer_info().is_some_and(|info| info.capabilities.roots.is_some()) {
            return false;
        }
        match tokio::time::timeout(Duration::from_secs(10), peer.list_roots()).await {
            Ok(Ok(list)) => self.roots.set_from_uris(list.roots.iter().map(|r| r.uri.as_str())),
            _ => false,
        }
    }

    /// The operation journal beside settings.toml, shared with the window (None: the config
    /// folder isn't known, so nothing is written down).
    pub(crate) fn journal(&self) -> Option<catamaran_core::journal::Journal> {
        self.store.config_dir().map(|dir| catamaran_core::journal::Journal::open(dir))
    }

    async fn snapshot(&self) -> Result<Snapshot, ControlError> {
        self.store.snapshot().await
    }

    /// Asks the running window and hands back its answer as it is.
    pub(crate) async fn ask_window(&self, method: &str, params: Value) -> Result<Value, ControlError> {
        self.store.link.call(method, params).await
    }

    /// Asks the running window; `not_running` and the rest come back as tool errors.
    async fn window(&self, method: &str, params: Value) -> ToolResult {
        match self.store.link.call(method, params).await {
            Ok(v) => done(v),
            Err(e) => failed(e),
        }
    }

    #[tool(
        description = "Is Catamaran running, and what does it show: the active panel, each panel's folder, cursor, marked items, view mode, sort and tabs.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn app_status(&self) -> ToolResult {
        match self.store.link.call("status", Value::Null).await {
            Ok(v) => done(json!({ "running": true, "window": v })),
            Err(e) if e.kind == "not_running" => done(json!({ "running": false, "hint": "app_open starts it; options and shortcuts can still be changed while it is closed" })),
            Err(e) => failed(e),
        }
    }

    #[tool(
        description = "Start Catamaran (if it isn't running), optionally with a folder for each panel, and wait until it can be controlled.",
        annotations(read_only_hint = false, destructive_hint = false, open_world_hint = false)
    )]
    async fn app_open(&self, Parameters(p): Parameters<AppOpenParams>) -> ToolResult {
        if let Ok(v) = self.store.link.call("status", Value::Null).await {
            if p.left.is_none() && p.right.is_none() {
                return done(json!({ "started": false, "note": "Catamaran was already running", "window": v }));
            }
            let mut out = Vec::new();
            for (side, path) in [("left", &p.left), ("right", &p.right.clone().or(p.left.clone()))] {
                if let Some(path) = path {
                    out.push(self.store.link.call("panel.go", json!({ "side": side, "path": path })).await.map_err(|e| e.message));
                }
            }
            return done(json!({ "started": false, "note": "Catamaran was already running; opened the folders in it", "panels": format!("{out:?}") }));
        }
        let Some(exe) = self.app_exe() else {
            return failed(ControlError::new("failed", "Can't find catamaran.exe next to catamaran-mcp; start the server with --app <path to catamaran.exe>"));
        };
        let mut cmd = std::process::Command::new(&exe);
        cmd.args(p.left.iter().chain(p.right.iter()));
        if let Err(e) = cmd.spawn() {
            return failed(ControlError::new("failed", format!("{}: {e}", exe.display())));
        }
        // It answers once the window listens (and the user allowed AI control, if asked).
        for _ in 0..60 {
            tokio::time::sleep(Duration::from_millis(500)).await;
            match self.store.link.call("status", Value::Null).await {
                Ok(v) => return done(json!({ "started": true, "window": v })),
                Err(e) if e.kind == "not_running" => continue,
                Err(e) => return failed(e),
            }
        }
        failed(ControlError::new("timeout", "Catamaran started but didn't answer within 30 s"))
    }

    fn app_exe(&self) -> Option<PathBuf> {
        if let Some(p) = &self.config.app_path {
            return Some(p.clone());
        }
        let here = std::env::current_exe().ok()?;
        let exe = here.with_file_name(if cfg!(windows) { "catamaran.exe" } else { "catamaran" });
        exe.exists().then_some(exe)
    }

    #[tool(
        description = "Find where something is in Catamaran: options (with their Options page, settings path and current value), commands and their keys, menu items, built-in keys and planned features. Use it for \"where is…\", \"how do I…\" and \"which key…\" questions, and to find the settings path for options_set.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn ui_find(&self, Parameters(p): Parameters<FindParams>) -> ToolResult {
        let s = match self.snapshot().await {
            Ok(s) => s,
            Err(e) => return failed(e),
        };
        let hits = model::find(&s.schema, &s.state, &p.query, p.limit.unwrap_or(12).clamp(1, 50));
        let note = if hits.is_empty() { "No match; try other words, or options_describe / commands_list for everything." } else { "" };
        done(json!({ "query": p.query, "hits": hits, "note": note }))
    }

    #[tool(
        description = "Describe the options of one Configuration > Options page (or all): settings path, label, page, group, type, choices or range, default and current value.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn options_describe(&self, Parameters(p): Parameters<DescribeParams>) -> ToolResult {
        let s = match self.snapshot().await {
            Ok(s) => s,
            Err(e) => return failed(e),
        };
        let defs = match s.schema.page(p.page.as_deref()) {
            Ok(d) => d,
            Err(why) => return refused(vec![why]),
        };
        let options: Vec<Value> = defs
            .iter()
            .map(|d| {
                let mut v = serde_json::to_value(d).unwrap_or_default();
                v["current"] = model::current(&s.state, d);
                v
            })
            .collect();
        let planned: Vec<&model::Planned> = s
            .schema
            .planned
            .iter()
            .filter(|pl| p.page.as_deref().is_none_or(|page| pl.page.eq_ignore_ascii_case(page)))
            .collect();
        done(json!({ "running": s.live, "options": options, "plannedNotAvailable": planned }))
    }

    #[tool(description = "Current values of options by settings path (all options when no paths are given).", annotations(read_only_hint = true, open_world_hint = false))]
    async fn options_get(&self, Parameters(p): Parameters<GetParams>) -> ToolResult {
        let s = match self.snapshot().await {
            Ok(s) => s,
            Err(e) => return failed(e),
        };
        let mut values = Map::new();
        let mut unknown = Vec::new();
        match p.paths {
            Some(paths) => {
                for path in paths {
                    match s.schema.option(&path) {
                        Some(d) => {
                            values.insert(path, model::current(&s.state, d));
                        }
                        None => unknown.push(path),
                    }
                }
            }
            None => {
                for d in &s.schema.options {
                    values.insert(d.path.clone(), model::current(&s.state, d));
                }
            }
        }
        done(json!({ "running": s.live, "values": values, "unknownPaths": unknown }))
    }

    #[tool(
        description = "Change options, layout, colours and fonts by settings path (find paths with ui_find or options_describe). All values are checked first; if any is refused nothing changes. With Catamaran running the window updates at once and shows an Undo note; when closed, settings.toml is written for the next start. Use dry_run to show the user before → after first.",
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn options_set(&self, Parameters(p): Parameters<SetParams>) -> ToolResult {
        let s = match self.snapshot().await {
            Ok(s) => s,
            Err(e) => return failed(e),
        };
        let (changes, problems) = model::plan_options(&s.schema, &s.state, &p.changes);
        if !problems.is_empty() {
            return refused(problems);
        }
        if changes.is_empty() {
            return done(json!({ "changed": [], "note": "Everything already has these values" }));
        }
        if p.dry_run.unwrap_or(false) {
            return done(json!({ "dryRun": true, "wouldChange": changes, "note": mode_note(s.live) }));
        }
        let set: Map<String, Value> = changes.iter().map(|c| (c.path.clone(), c.after.clone())).collect();
        match self.store.apply(s.live, set, format!("Changed by AI: {}", summary_of(&changes))).await {
            Ok(r) => done(json!({ "changed": changes, "result": r })),
            Err(e) => failed(e),
        }
    }

    #[tool(
        description = "Undo the last change made through MCP in the running Catamaran (options, shortcuts, button bars, hotlist); the window keeps the last 20.",
        annotations(read_only_hint = false, destructive_hint = false, open_world_hint = false)
    )]
    async fn options_undo(&self) -> ToolResult {
        self.window("undo", Value::Null).await
    }

    #[tool(
        description = "Put options back to their defaults: the given settings paths, or every option of one Options page. Use dry_run first.",
        annotations(read_only_hint = false, destructive_hint = true, idempotent_hint = true, open_world_hint = false)
    )]
    async fn options_reset(&self, Parameters(p): Parameters<ResetParams>) -> ToolResult {
        let s = match self.snapshot().await {
            Ok(s) => s,
            Err(e) => return failed(e),
        };
        let mut wanted = Map::new();
        if let Some(page) = &p.page {
            match s.schema.page(Some(page)) {
                Ok(defs) => defs.iter().for_each(|d| {
                    wanted.insert(d.path.clone(), d.default.clone());
                }),
                Err(why) => return refused(vec![why]),
            }
        }
        for path in p.paths.unwrap_or_default() {
            match s.schema.option(&path) {
                Some(d) => {
                    wanted.insert(path, d.default.clone());
                }
                None => return refused(vec![format!("{path}: no such option")]),
            }
        }
        if wanted.is_empty() {
            return refused(vec!["Give paths or a page to reset".into()]);
        }
        let (changes, problems) = model::plan_options(&s.schema, &s.state, &wanted);
        if !problems.is_empty() {
            return refused(problems);
        }
        if changes.is_empty() {
            return done(json!({ "changed": [], "note": "Already at the defaults" }));
        }
        if p.dry_run.unwrap_or(false) {
            return done(json!({ "dryRun": true, "wouldChange": changes, "note": mode_note(s.live) }));
        }
        let set: Map<String, Value> = changes.iter().map(|c| (c.path.clone(), c.after.clone())).collect();
        match self.store.apply(s.live, set, format!("Reset by AI: {}", summary_of(&changes))).await {
            Ok(r) => done(json!({ "changed": changes, "result": r })),
            Err(e) => failed(e),
        }
    }

    #[tool(description = "The commands on a button bar, in order (\"-\" = separator), and its default.", annotations(read_only_hint = true, open_world_hint = false))]
    async fn button_bar_get(&self, Parameters(p): Parameters<BarParams>) -> ToolResult {
        let s = match self.snapshot().await {
            Ok(s) => s,
            Err(e) => return failed(e),
        };
        let key = match bar_key(p.bar.as_deref()) {
            Ok(k) => k,
            Err(why) => return refused(vec![why]),
        };
        let default = s.schema.defaults.get(key).cloned().unwrap_or(Value::Null);
        let items = s.state.get(key).filter(|v| v.is_array()).cloned().unwrap_or_else(|| default.clone());
        done(json!({ "bar": key, "items": items, "default": default, "shown": model::get_path(&s.state, if key == "buttonBar" { "layout.buttonBar" } else { "layout.buttonBar2" }) }))
    }

    #[tool(
        description = "Set the commands on a button bar (ids from commands_list, \"-\" for separators; [\"default\"] for the default bar). Showing or hiding a bar is an option: layout.buttonBar / layout.buttonBar2.",
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn button_bar_set(&self, Parameters(p): Parameters<BarSetParams>) -> ToolResult {
        let s = match self.snapshot().await {
            Ok(s) => s,
            Err(e) => return failed(e),
        };
        let key = match bar_key(p.bar.as_deref()) {
            Ok(k) => k,
            Err(why) => return refused(vec![why]),
        };
        let items = if p.items == ["default"] {
            s.schema.defaults.get(key).and_then(Value::as_array).map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect()).unwrap_or_default()
        } else {
            p.items
        };
        let items = match model::check_bar(&s.schema, &items) {
            Ok(i) => i,
            Err(problems) => return refused(problems),
        };
        let before = s.state.get(key).cloned().unwrap_or(Value::Null);
        if p.dry_run.unwrap_or(false) {
            return done(json!({ "dryRun": true, "bar": key, "before": before, "after": items, "note": mode_note(s.live) }));
        }
        let label = if key == "buttonBar" { "button bar" } else { "button bar 2" };
        let set = Map::from_iter([(key.to_string(), json!(items))]);
        match self.store.apply(s.live, set, format!("Changed by AI: {label} ({} buttons)", items.iter().filter(|i| *i != "-").count())).await {
            Ok(r) => done(json!({ "bar": key, "before": before, "after": items, "result": r })),
            Err(e) => failed(e),
        }
    }

    #[tool(
        description = "The keymap: every command with its built-in key and the user's own keys, keys switched off, user keys that override built-in ones, commands without any key, and the built-in keys of the F1 list. Start here before recommending shortcuts.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn shortcuts_list(&self) -> ToolResult {
        match self.snapshot().await {
            Ok(s) => {
                let mut map = model::keymap(&s.schema, &s.state);
                map["running"] = json!(s.live);
                done(map)
            }
            Err(e) => failed(e),
        }
    }

    #[tool(
        description = "Set the user's own shortcuts (Configuration > Options > Misc > Keyboard). Each key is checked; the report says which built-in meaning each new key replaces. Use dry_run to show the user that report before applying a set of recommended shortcuts. Your keys win over the built-in ones.",
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn shortcuts_set(&self, Parameters(p): Parameters<KeysSetParams>) -> ToolResult {
        let s = match self.snapshot().await {
            Ok(s) => s,
            Err(e) => return failed(e),
        };
        let (keys, report) = match model::plan_keys(&s.schema, &s.state, &p.keys) {
            Ok(r) => r,
            Err(problems) => return refused(problems),
        };
        if report.is_empty() {
            return done(json!({ "changed": [], "note": "These keys already do that" }));
        }
        if p.dry_run.unwrap_or(false) {
            return done(json!({ "dryRun": true, "wouldChange": report, "note": mode_note(s.live) }));
        }
        let summary = format!(
            "Shortcuts changed by AI: {}",
            report.iter().take(4).map(|c| format!("{} → {}", c.key, c.command_title.clone().unwrap_or_else(|| short(&json!(c.command))))).collect::<Vec<_>>().join(", ")
        ) + &if report.len() > 4 { format!(" and {} more", report.len() - 4) } else { String::new() };
        let set = Map::from_iter([("keys".to_string(), json!(keys))]);
        match self.store.apply(s.live, set, summary).await {
            Ok(r) => done(json!({ "changed": report, "result": r })),
            Err(e) => failed(e),
        }
    }

    #[tool(
        description = "Remove the user's own shortcuts (the given keys, or all of them), so the built-in keys apply again. Use dry_run first.",
        annotations(read_only_hint = false, destructive_hint = true, idempotent_hint = true, open_world_hint = false)
    )]
    async fn shortcuts_reset(&self, Parameters(p): Parameters<KeysResetParams>) -> ToolResult {
        let s = match self.snapshot().await {
            Ok(s) => s,
            Err(e) => return failed(e),
        };
        let current = model::user_keys(&s.state);
        let keys: Vec<String> = p.keys.unwrap_or_else(|| current.keys().cloned().collect());
        let wanted: Map<String, Value> = keys.into_iter().map(|k| (k, Value::Null)).collect();
        if p.dry_run.unwrap_or(false) {
            return match model::plan_keys(&s.schema, &s.state, &wanted) {
                Ok((_, report)) => done(json!({ "dryRun": true, "wouldRemove": report })),
                Err(problems) => refused(problems),
            };
        }
        self.shortcuts_set(Parameters(KeysSetParams { keys: wanted, dry_run: None })).await
    }

    #[tool(description = "Every Catamaran command id with its title, key, whether it opens a dialog, and (when running) whether its toggle is on.", annotations(read_only_hint = true, open_world_hint = false))]
    async fn commands_list(&self) -> ToolResult {
        match self.store.link.call("commands", Value::Null).await {
            Ok(v) => done(v),
            Err(e) if e.kind == "not_running" => match self.snapshot().await {
                Ok(s) => done(json!({ "running": false, "commands": s.schema.commands })),
                Err(e) => failed(e),
            },
            Err(e) => failed(e),
        }
    }

    #[tool(
        description = "Run a Catamaran command by id, as its button would (reread, swap panels, view modes, show hidden files, open the Search dialog…). Not the command line: no programs are run. Needs Catamaran running: unlike options_set and shortcuts_set, commands can't be saved for the next start. ui_find names a better tool where there is one (hotlist_*, panel_view, file tools).",
        annotations(read_only_hint = false, destructive_hint = false, open_world_hint = false)
    )]
    async fn command_run(&self, Parameters(p): Parameters<CommandParams>) -> ToolResult {
        self.window("command", json!({ "id": p.id })).await
    }

    #[tool(
        description = "Open a folder (or a hotlist entry by name) in a panel of the running Catamaran, optionally in a new tab and with the cursor on a name.",
        annotations(read_only_hint = false, destructive_hint = false, open_world_hint = false)
    )]
    async fn panel_go(&self, Parameters(p): Parameters<GoParams>) -> ToolResult {
        self.window("panel.go", json!({ "path": p.path, "side": p.side, "select": p.select, "newTab": p.new_tab.unwrap_or(false) })).await
    }

    #[tool(description = "Move the cursor and mark or unmark names in a panel of the running Catamaran.", annotations(read_only_hint = false, destructive_hint = false, open_world_hint = false))]
    async fn panel_select(&self, Parameters(p): Parameters<SelectParams>) -> ToolResult {
        self.window(
            "panel.select",
            json!({ "side": p.side, "cursor": p.cursor, "mark": p.mark, "unmark": p.unmark, "clear": p.clear.unwrap_or(false), "focus": p.focus.unwrap_or(false) }),
        )
        .await
    }

    #[tool(description = "Set a panel's view mode (brief, full, tree) and sort column in the running Catamaran.", annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = true, open_world_hint = false))]
    async fn panel_view(&self, Parameters(p): Parameters<ViewParams>) -> ToolResult {
        self.window("panel.view", json!({ "side": p.side, "mode": p.mode, "view": p.view, "column_set": p.column_set, "sort": p.sort, "descending": p.descending })).await
    }

    #[tool(description = "The directory hotlist (Ctrl+D): the saved folders. Each entry is a folder path, or, once the user has given the list titles or submenus, a table: {path, title?, target? (a folder for the other panel), depth?} for a folder, {title, depth?} for a submenu (the deeper entries after it are inside it), {sep: true} for a separator.", annotations(read_only_hint = true, open_world_hint = false))]
    async fn hotlist_list(&self) -> ToolResult {
        match self.snapshot().await {
            Ok(s) => done(json!({ "running": s.live, "hotlist": s.state.get("hotlist").cloned().unwrap_or(json!([])) })),
            Err(e) => failed(e),
        }
    }

    #[tool(description = "Add a folder to the end of the directory hotlist.", annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = true, open_world_hint = false))]
    async fn hotlist_add(&self, Parameters(p): Parameters<HotlistParams>) -> ToolResult {
        self.hotlist_change(p.path, true).await
    }

    #[tool(description = "Remove a folder (by path, name or title) from the directory hotlist; submenus and separators stay.", annotations(read_only_hint = false, destructive_hint = true, idempotent_hint = true, open_world_hint = false))]
    async fn hotlist_remove(&self, Parameters(p): Parameters<HotlistParams>) -> ToolResult {
        self.hotlist_change(p.path, false).await
    }

    async fn hotlist_change(&self, path: String, add: bool) -> ToolResult {
        let s = match self.snapshot().await {
            Ok(s) => s,
            Err(e) => return failed(e),
        };
        let mut list: Vec<Value> = s.state.get("hotlist").and_then(Value::as_array).cloned().unwrap_or_default();
        let path = path.trim().to_string();
        let summary = if add {
            if !std::path::Path::new(&path).is_dir() {
                return refused(vec![format!("{path}: not a folder")]);
            }
            if !hotlist_add(&mut list, &path) {
                return done(json!({ "hotlist": list, "note": "Already in the hotlist" }));
            }
            format!("Added to the hotlist by AI: {path}")
        } else {
            if !hotlist_remove(&mut list, &path) {
                return refused(vec![format!("{path}: not in the hotlist")]);
            }
            format!("Removed from the hotlist by AI: {path}")
        };
        let set = Map::from_iter([("hotlist".to_string(), json!(list))]);
        match self.store.apply(s.live, set, summary).await {
            Ok(r) => done(json!({ "hotlist": list, "result": r })),
            Err(e) => failed(e),
        }
    }
}

/// The folder of a hotlist entry: the entry itself (a plain path) or its `path` (an entry with a
/// title, in a submenu…). Submenus and separators have none.
fn hotlist_path(entry: &Value) -> Option<&str> {
    entry.as_str().or_else(|| entry.get("path").and_then(Value::as_str))
}

/// Adds `path` at the end of the hotlist, as the list holds its entries (plain paths, or tables
/// once it has titles or submenus). False: it is in the list already.
fn hotlist_add(list: &mut Vec<Value>, path: &str) -> bool {
    if list.iter().filter_map(hotlist_path).any(|p| p.eq_ignore_ascii_case(path)) {
        return false;
    }
    let plain = list.iter().all(Value::is_string);
    list.push(if plain { json!(path) } else { json!({ "path": path }) });
    true
}

/// Removes the folders that `name` means: their path, their folder's name or their title (with
/// or without the `&` of its access key). Submenus and separators stay. False: none found.
fn hotlist_remove(list: &mut Vec<Value>, name: &str) -> bool {
    let before = list.len();
    list.retain(|entry| {
        let Some(p) = hotlist_path(entry) else { return true };
        let folder = p.trim_end_matches(['\\', '/']).rsplit(['\\', '/']).next().unwrap_or("");
        let title = entry.get("title").and_then(Value::as_str).unwrap_or("");
        let hit = p.eq_ignore_ascii_case(name)
            || folder.eq_ignore_ascii_case(name)
            || (!title.is_empty() && (title.eq_ignore_ascii_case(name) || title.replace('&', "").eq_ignore_ascii_case(name)));
        !hit
    });
    list.len() != before
}

fn bar_key(bar: Option<&str>) -> Result<&'static str, String> {
    match bar.map(|b| b.trim().to_ascii_lowercase()).as_deref() {
        None | Some("") | Some("horizontal") | Some("main") | Some("1") | Some("buttonbar") => Ok("buttonBar"),
        Some("vertical") | Some("2") | Some("buttonbar2") => Ok("buttonBar2"),
        Some(other) => Err(format!("No bar \"{other}\": use \"horizontal\" or \"vertical\"")),
    }
}

// ---------- Prompts ----------

#[prompt_router]
impl Catamaran {
    /// Propose shortcuts for what the user wants, show them, and apply them only after the user agrees.
    #[prompt(name = "recommend_shortcuts")]
    async fn recommend_shortcuts(&self, Parameters(p): Parameters<RecommendParams>) -> Vec<PromptMessage> {
        let goal = p.goal.filter(|g| !g.trim().is_empty()).unwrap_or_else(|| "quick access to the commands I use most".into());
        vec![PromptMessage::new_text(
            Role::User,
            format!(
                "Recommend keyboard shortcuts for Catamaran. My goal: {goal}.\n\n\
                 1. Call shortcuts_list to see the current keymap: built-in keys, my own keys, keys switched off, and commands without a key.\n\
                 2. Propose a small set of shortcuts that serves the goal. Prefer commands without a key, and avoid keys whose built-in meaning I probably use (cursor keys, Enter, F3–F8, Tab).\n\
                 3. Call shortcuts_set with dry_run: true and show me the result as a table: key, command, and what it replaces.\n\
                 4. Apply them with shortcuts_set (without dry_run) only after I say yes. Tell me that the window shows an Undo note, and that options_undo reverts it."
            ),
        )]
    }
}

#[tool_handler(router = self.tool_router)]
#[prompt_handler(router = self.prompt_router)]
impl ServerHandler for Catamaran {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().enable_tool_list_changed().enable_prompts().build()).with_instructions(
            "Catamaran is a dual-pane file manager. These tools find things in it (ui_find), read and change its options, layout, \
             colours, fonts, button bars and keyboard shortcuts, and drive its panels (open folders, select, view modes, commands). \
             Option and shortcut changes are checked first and refused with reasons if invalid; offer dry_run to the user before \
             larger changes. With Catamaran running, changes show at once with an Undo note in its window; when it is closed, \
             option and shortcut changes are written to its settings file for the next start. The window asks its user once \
             before allowing AI control. \
             The file tools (list_dir, search, read_text, copy, move, delete, pack…) work without the window, only inside the \
             allowed folders (allowed_folders lists them), with absolute paths. Copy, move and unpack keep existing files unless \
             on_conflict says otherwise; delete moves to the Recycle Bin. Long operations report progress and can be cancelled; \
             operation_status shows the last one's summary.",
        )
    }

    async fn list_tools(
        &self,
        request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        rmcp::handler::server::common::reject_cursor(request.as_ref())?;
        self.client_roots(&context.peer, false).await;
        let no_roots = self.roots.is_empty();
        let tools = self.tool_router.list_all().into_iter().filter(|t| !(no_roots && self.file_tools.contains(t.name.as_ref()))).collect();
        let cache_hints = context.protocol_version().is_some_and(|v| v >= rmcp::model::ProtocolVersion::V_2026_07_28);
        Ok(ListToolsResult {
            result_type: Some(rmcp::model::ResultType::COMPLETE),
            tools,
            meta: None,
            next_cursor: None,
            ttl_ms: cache_hints.then_some(0),
            cache_scope: cache_hints.then_some(rmcp::model::CacheScope::Public),
        })
    }

    async fn call_tool(&self, request: CallToolRequestParams, context: RequestContext<RoleServer>) -> Result<CallToolResponse, ErrorData> {
        if self.file_tools.contains(request.name.as_ref()) {
            self.client_roots(&context.peer, false).await;
            if self.roots.is_empty() {
                return Err(ErrorData::invalid_params(
                    format!("{}: no folders are open to the file tools (start catamaran-mcp with --root, or share roots from the client)", request.name),
                    None,
                ));
            }
        }
        let tcc = ToolCallContext::new(self, request, context);
        self.tool_router.call(tcc).await
    }

    async fn on_roots_list_changed(&self, context: NotificationContext<RoleServer>) {
        let this = self.clone();
        // Asking the client is a request: not from inside its own notification's handling.
        tokio::spawn(async move {
            if this.client_roots(&context.peer, true).await {
                let _ = context.peer.notify_tool_list_changed().await;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hotlist_of_plain_paths_stays_plain() {
        let mut list = vec![json!("C:\\"), json!("D:\\Projects")];
        assert!(hotlist_add(&mut list, "E:\\New"));
        assert!(!hotlist_add(&mut list, "d:\\projects"), "already there, whatever the case");
        assert_eq!(list, vec![json!("C:\\"), json!("D:\\Projects"), json!("E:\\New")]);
        assert!(hotlist_remove(&mut list, "projects"), "by the folder's name");
        assert!(hotlist_remove(&mut list, "e:\\new"), "by its path");
        assert!(!hotlist_remove(&mut list, "Nowhere"));
        assert_eq!(list, vec![json!("C:\\")]);
    }

    #[test]
    fn hotlist_with_titles_and_submenus_keeps_them() {
        let mut list = vec![
            json!({ "path": "C:\\Projects", "title": "&Work" }),
            json!({ "title": "Photos" }),
            json!({ "path": "D:\\Media\\2025", "depth": 1, "target": "E:\\Backup" }),
            json!({ "sep": true }),
        ];
        let before = list.clone();
        assert!(!hotlist_add(&mut list, "d:\\media\\2025"), "known inside a submenu too");
        assert!(hotlist_add(&mut list, "E:\\New"));
        assert_eq!(list[..4], before[..], "nothing of the user's entries is lost");
        assert_eq!(list[4], json!({ "path": "E:\\New" }));

        assert!(!hotlist_remove(&mut list, "Photos"), "a submenu is not a folder");
        assert!(hotlist_remove(&mut list, "work"), "by its title, without the & of its key");
        assert!(hotlist_remove(&mut list, "2025"));
        assert_eq!(list, vec![json!({ "title": "Photos" }), json!({ "sep": true }), json!({ "path": "E:\\New" })]);
    }
}
