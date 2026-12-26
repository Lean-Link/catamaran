//! What the server knows about Catamaran's options, commands and keys, and the checks it makes
//! before anything changes. The same code runs whether the change goes to the running window or
//! straight into settings.toml, so both refuse and report the same things.
//!
//! The schema comes from the window (`schema` request, or options-schema.json that the window
//! writes at every start): every option of Configuration > Options with its page, group, label,
//! settings path, type, choices or range and default; the planned options; the commands; the
//! built-in keys of the F1 list; the menu items. The state is the settings as settings.toml
//! holds them (top-level keys: `layout`, `font`, `keys`, `buttonBar`, `hotlist`…).

use crate::keys;
use catamaran_core::settings::normalize_hex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

#[derive(Deserialize, Serialize, Default, Debug, Clone)]
#[serde(rename_all = "camelCase", default)]
pub struct Schema {
    pub version: String,
    pub options: Vec<OptionDef>,
    pub planned: Vec<Planned>,
    pub commands: Vec<CommandDef>,
    pub builtin_keys: Vec<BuiltinKey>,
    pub menus: Vec<MenuItem>,
    /// Defaults that aren't options: `buttonBar`, `buttonBar2`.
    pub defaults: Map<String, Value>,
}

#[derive(Deserialize, Serialize, Default, Debug, Clone)]
#[serde(rename_all = "camelCase", default)]
pub struct OptionDef {
    pub path: String,
    pub label: String,
    pub page: String,
    pub page_id: String,
    pub group: String,
    /// "bool", "choice", "number", "text" or "color".
    #[serde(rename = "type")]
    pub kind: String,
    pub choices: Vec<Choice>,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub step: Option<f64>,
    pub unit: Option<String>,
    pub default: Value,
}

#[derive(Deserialize, Serialize, Default, Debug, Clone)]
#[serde(default)]
pub struct Choice {
    pub value: Value,
    pub label: String,
}

#[derive(Deserialize, Serialize, Default, Debug, Clone)]
#[serde(rename_all = "camelCase", default)]
pub struct Planned {
    pub label: String,
    pub page: String,
    pub group: String,
}

#[derive(Deserialize, Serialize, Default, Debug, Clone)]
#[serde(rename_all = "camelCase", default)]
pub struct CommandDef {
    pub id: String,
    pub title: String,
    /// The built-in shortcut ("" for none).
    pub key: String,
    /// Opens a dialog in the window instead of acting at once.
    pub dialog: bool,
    /// Whether command_run may run it (not the ones that start programs or change files).
    #[serde(default = "yes")]
    pub runnable: bool,
    /// Why not, when it may not.
    pub not_runnable_why: Option<String>,
}

fn yes() -> bool {
    true
}

#[derive(Deserialize, Serialize, Default, Debug, Clone)]
#[serde(default)]
pub struct BuiltinKey {
    pub keys: String,
    pub what: String,
}

#[derive(Deserialize, Serialize, Default, Debug, Clone)]
#[serde(default)]
pub struct MenuItem {
    /// "Files > Pack…"
    pub path: String,
    pub key: String,
    pub enabled: bool,
}

impl Schema {
    pub fn option(&self, path: &str) -> Option<&OptionDef> {
        self.options.iter().find(|o| o.path == path)
    }

    pub fn command(&self, id: &str) -> Option<&CommandDef> {
        self.commands.iter().find(|c| c.id == id)
    }

    /// The options of one page (by id or title, any case), or all of them.
    pub fn page(&self, page: Option<&str>) -> Result<Vec<&OptionDef>, String> {
        let Some(page) = page.map(str::trim).filter(|p| !p.is_empty()) else {
            return Ok(self.options.iter().collect());
        };
        let list: Vec<&OptionDef> = self
            .options
            .iter()
            .filter(|o| o.page_id.eq_ignore_ascii_case(page) || o.page.eq_ignore_ascii_case(page))
            .collect();
        if list.is_empty() {
            let mut pages: Vec<&str> = self.options.iter().map(|o| o.page_id.as_str()).collect();
            pages.dedup();
            return Err(format!("No Options page \"{page}\". Pages: {}", pages.join(", ")));
        }
        Ok(list)
    }

    /// Who uses `key` without the user's own shortcuts: commands' built-in keys and F1 list lines.
    pub fn builtin_uses(&self, key: &str) -> Vec<String> {
        let mut uses: Vec<String> = self
            .commands
            .iter()
            .filter(|c| keys::normalize(&c.key).is_ok_and(|k| k == key))
            .map(|c| format!("{} (command {})", c.title, c.id))
            .collect();
        for b in &self.builtin_keys {
            if keys::keys_in_help(&b.keys).iter().any(|k| k == key) && !uses.iter().any(|u| u.starts_with(&b.what)) {
                uses.push(b.what.clone());
            }
        }
        uses
    }
}

// ---------- Reading and writing paths ----------

pub fn get_path<'a>(state: &'a Map<String, Value>, path: &str) -> Option<&'a Value> {
    let mut parts = path.split('.');
    let mut cur = state.get(parts.next()?)?;
    for p in parts {
        cur = cur.get(p)?;
    }
    Some(cur)
}

pub fn set_path(state: &mut Map<String, Value>, path: &str, value: Value) {
    let mut parts: Vec<&str> = path.split('.').collect();
    let last = parts.pop().unwrap_or_default();
    let mut cur = state;
    for p in parts {
        let entry = cur.entry(p.to_string()).or_insert_with(|| Value::Object(Map::new()));
        if !entry.is_object() {
            *entry = Value::Object(Map::new());
        }
        cur = entry.as_object_mut().expect("object");
    }
    cur.insert(last.to_string(), value);
}

/// The current value of an option: the state's, else its default.
pub fn current(state: &Map<String, Value>, def: &OptionDef) -> Value {
    get_path(state, &def.path).cloned().unwrap_or_else(|| def.default.clone())
}

// ---------- Checking option values ----------

/// The value to store for `value`, or why the option refuses it. Choices may be given by value or
/// by label; numbers are rounded to the option's step; colours become `#rrggbb`.
pub fn check(def: &OptionDef, value: &Value) -> Result<Value, String> {
    match def.kind.as_str() {
        "bool" => match value {
            Value::Bool(_) => Ok(value.clone()),
            Value::String(s) if matches!(s.to_ascii_lowercase().as_str(), "true" | "on" | "yes") => Ok(json!(true)),
            Value::String(s) if matches!(s.to_ascii_lowercase().as_str(), "false" | "off" | "no") => Ok(json!(false)),
            _ => Err("expects true or false".into()),
        },
        "choice" => {
            let by_value = def.choices.iter().find(|c| &c.value == value);
            let by_label = || {
                let text = value.as_str()?.trim();
                def.choices.iter().find(|c| {
                    c.label.eq_ignore_ascii_case(text) || c.value.as_str().is_some_and(|v| v.eq_ignore_ascii_case(text))
                })
            };
            match by_value.or_else(by_label) {
                Some(c) => Ok(c.value.clone()),
                None => Err(format!(
                    "expects one of: {}",
                    def.choices.iter().map(|c| format!("{} ({})", c.value, c.label)).collect::<Vec<_>>().join(", ")
                )),
            }
        }
        "number" => {
            let n = match value {
                Value::Number(n) => n.as_f64(),
                Value::String(s) => s.trim().trim_end_matches(def.unit.as_deref().unwrap_or("")).trim().parse().ok(),
                _ => None,
            }
            .ok_or("expects a number")?;
            let step = def.step.filter(|s| *s > 0.0).unwrap_or(1.0);
            let n = (n / step).round() * step;
            if def.min.is_some_and(|min| n < min) || def.max.is_some_and(|max| n > max) {
                return Err(format!(
                    "must be between {} and {}{}",
                    fmt_num(def.min.unwrap_or(f64::MIN)),
                    fmt_num(def.max.unwrap_or(f64::MAX)),
                    def.unit.as_deref().map(|u| format!(" {u}")).unwrap_or_default()
                ));
            }
            Ok(if n.fract() == 0.0 { json!(n as i64) } else { json!(n) })
        }
        "text" => match value {
            Value::String(s) if s.len() <= 4096 => Ok(value.clone()),
            Value::String(_) => Err("is too long (at most 4096 characters)".into()),
            _ => Err("expects text".into()),
        },
        "color" => value.as_str().and_then(normalize_hex).map(Value::String).ok_or_else(|| "expects a colour like #1e90ff".into()),
        other => Err(format!("can't be changed through MCP (type {other})")),
    }
}

fn fmt_num(n: f64) -> String {
    if n.fract() == 0.0 { format!("{}", n as i64) } else { format!("{n}") }
}

/// One line of a change report.
#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct Change {
    pub path: String,
    pub label: String,
    pub before: Value,
    pub after: Value,
}

/// Checks every change; all must pass. Returns the changes that differ from now (unchanged
/// values are left out) and the problems, one per refused path.
pub fn plan_options(schema: &Schema, state: &Map<String, Value>, changes: &Map<String, Value>) -> (Vec<Change>, Vec<String>) {
    let mut out = Vec::new();
    let mut problems = Vec::new();
    for (path, value) in changes {
        let Some(def) = schema.option(path) else {
            let planned = schema.planned.iter().any(|p| p.label.eq_ignore_ascii_case(path));
            problems.push(if planned {
                format!("{path}: Catamaran doesn't have this option yet (it is planned)")
            } else {
                format!("{path}: no such option (options_describe lists them; ui_find finds them by name)")
            });
            continue;
        };
        match check(def, value) {
            Ok(after) => {
                let before = current(state, def);
                if before != after {
                    out.push(Change { path: path.clone(), label: def.label.clone(), before, after });
                }
            }
            Err(why) => problems.push(format!("{path} ({}): {why}", def.label)),
        }
    }
    (out, problems)
}

// ---------- Shortcuts ----------

/// The user's own shortcuts from the state: key → command id ("" = built-in key switched off).
pub fn user_keys(state: &Map<String, Value>) -> BTreeMap<String, String> {
    state
        .get("keys")
        .and_then(Value::as_object)
        .map(|m| m.iter().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))).collect())
        .unwrap_or_default()
}

#[derive(Serialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct KeyChange {
    pub key: String,
    /// The command it will run, "" when the key is switched off, null when the user's own key is
    /// removed (the built-in meaning comes back).
    pub command: Option<String>,
    pub command_title: Option<String>,
    /// The user's own binding it replaces, if any.
    pub was: Option<String>,
    /// What the key does without the user's shortcuts; this new shortcut wins over it.
    pub overrides_builtin: Vec<String>,
}

/// Checks `wanted` (key → command id, "" to switch the key off, null to remove the user's own key)
/// and returns the new map of the user's keys with a report, or the problems.
pub fn plan_keys(
    schema: &Schema,
    state: &Map<String, Value>,
    wanted: &Map<String, Value>,
) -> Result<(BTreeMap<String, String>, Vec<KeyChange>), Vec<String>> {
    let mut keys_now = user_keys(state);
    let mut report = Vec::new();
    let mut problems = Vec::new();
    let mut seen = BTreeMap::new();
    for (raw, value) in wanted {
        let key = match keys::normalize(raw) {
            Ok(k) => k,
            Err(why) => {
                problems.push(format!("\"{raw}\": {why}"));
                continue;
            }
        };
        if let Some(first) = seen.insert(key.clone(), raw.clone()) {
            problems.push(format!("\"{raw}\" and \"{first}\" are the same key ({key})"));
            continue;
        }
        if matches!(key.as_str(), "Tab" | "Shift+Tab" | "Escape" | "Shift+Escape") {
            problems.push(format!("{key} can't be changed (the window needs it for focus and dialogs)"));
            continue;
        }
        let command = match value {
            Value::Null => None,
            Value::String(id) if id.is_empty() => Some(String::new()),
            Value::String(id) => match schema.command(id) {
                Some(_) => Some(id.clone()),
                None => {
                    problems.push(format!("{key}: no command \"{id}\" (commands_list lists them)"));
                    continue;
                }
            },
            _ => {
                problems.push(format!("{key}: expects a command id, \"\" or null"));
                continue;
            }
        };
        let was = keys_now.get(&key).cloned();
        if was == command {
            continue;
        }
        match &command {
            Some(id) => keys_now.insert(key.clone(), id.clone()),
            None => keys_now.remove(&key),
        };
        report.push(KeyChange {
            command_title: command.as_deref().and_then(|id| schema.command(id)).map(|c| c.title.clone()),
            overrides_builtin: if command.is_some() { schema.builtin_uses(&key) } else { Vec::new() },
            key,
            command,
            was,
        });
    }
    if problems.is_empty() { Ok((keys_now, report)) } else { Err(problems) }
}

/// The effective keymap for `shortcuts_list`.
pub fn keymap(schema: &Schema, state: &Map<String, Value>) -> Value {
    let user = user_keys(state);
    let commands: Vec<Value> = schema
        .commands
        .iter()
        .map(|c| {
            let builtin = keys::normalize(&c.key).ok();
            let own: Vec<&String> = user.iter().filter(|(_, id)| *id == &c.id).map(|(k, _)| k).collect();
            // A built-in key still works unless the user gave that key to something else or
            // switched it off.
            let builtin_active = builtin.as_ref().is_some_and(|k| !user.contains_key(k));
            json!({
                "id": c.id, "title": c.title, "builtinKey": builtin, "builtinKeyActive": builtin_active,
                "userKeys": own, "opensDialog": c.dialog,
            })
        })
        .collect();
    let switched_off: Vec<&String> = user.iter().filter(|(_, id)| id.is_empty()).map(|(k, _)| k).collect();
    let overrides: Vec<Value> = user
        .iter()
        .filter(|(_, id)| !id.is_empty())
        .filter_map(|(k, id)| {
            let uses = schema.builtin_uses(k);
            let others: Vec<String> = uses.into_iter().filter(|u| !u.contains(&format!("command {id})"))).collect();
            (!others.is_empty()).then(|| json!({ "key": k, "command": id, "overridesBuiltin": others }))
        })
        .collect();
    let without_key: Vec<&str> = schema
        .commands
        .iter()
        .filter(|c| c.key.is_empty() && !user.values().any(|id| id == &c.id))
        .map(|c| c.id.as_str())
        .collect();
    json!({
        "commands": commands,
        "userKeys": user,
        "switchedOff": switched_off,
        "userKeysOverridingBuiltin": overrides,
        "commandsWithoutKey": without_key,
        "builtinKeys": schema.builtin_keys,
    })
}

/// Checks a button bar: command ids from the schema and "-" separators.
pub fn check_bar(schema: &Schema, items: &[String]) -> Result<Vec<String>, Vec<String>> {
    let bad: Vec<String> = items
        .iter()
        .filter(|id| id.as_str() != "-" && schema.command(id).is_none())
        .map(|id| format!("no command \"{id}\""))
        .collect();
    if bad.is_empty() { Ok(items.to_vec()) } else { Err(bad) }
}

// ---------- Finding things ----------

#[derive(Serialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Hit {
    /// "option", "planned option", "command", "menu" or "key".
    pub kind: &'static str,
    pub name: String,
    /// How to get there by hand.
    pub where_: String,
    /// How to change or run it through MCP, if it can be.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mcp: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current: Option<Value>,
    #[serde(skip)]
    score: u32,
}

/// Searches options, planned options, commands, menu items and built-in keys for `query`.
pub fn find(schema: &Schema, state: &Map<String, Value>, query: &str, limit: usize) -> Vec<Hit> {
    let words: Vec<String> = query
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric() && c != '+' && c != '.')
        .filter(|w| w.len() > 1 && !STOP_WORDS.contains(w))
        .map(str::to_string)
        .collect();
    if words.is_empty() {
        return Vec::new();
    }
    let score = |title: &str, rest: &str| -> u32 {
        let (title, rest) = (title.to_lowercase(), rest.to_lowercase());
        let mut total = 0;
        for w in &words {
            if title.contains(w.as_str()) {
                total += 3;
            } else if rest.contains(w.as_str()) {
                total += 1;
            } else {
                return 0;
            }
        }
        total
    };
    let mut hits = Vec::new();
    for o in &schema.options {
        let s = score(&o.label, &format!("{} {} {}", o.path, o.page, o.group));
        if s > 0 {
            hits.push(Hit {
                kind: "option",
                name: o.label.clone(),
                where_: format!("Configuration > Options > {} > {}", o.page, o.group),
                mcp: Some(format!("options_set {{\"{}\": …}}", o.path)),
                current: Some(current(state, o)),
                score: s + 1,
            });
        }
    }
    for c in &schema.commands {
        let s = score(&c.title, &format!("{} {}", c.id, c.key));
        if s > 0 {
            let key = keys::normalize(&c.key).ok();
            hits.push(Hit {
                kind: "command",
                name: c.title.clone(),
                where_: match &key {
                    Some(k) => format!("key {k}; button bar command \"{}\"", c.id),
                    None => format!("no key; button bar command \"{}\"", c.id),
                },
                mcp: tool_for_command(c),
                current: None,
                score: s + 1,
            });
        }
    }
    for m in &schema.menus {
        let s = score(m.path.rsplit(" > ").next().unwrap_or(&m.path), &format!("{} {}", m.path, m.key));
        if s > 0 {
            hits.push(Hit {
                kind: "menu",
                name: m.path.clone(),
                where_: if m.key.is_empty() { m.path.clone() } else { format!("{} ({})", m.path, m.key) }
                    + if m.enabled { "" } else { " (greyed: not in Catamaran yet)" },
                mcp: None,
                current: None,
                score: s,
            });
        }
    }
    for b in &schema.builtin_keys {
        let s = score(&b.what, &b.keys);
        if s > 0 {
            hits.push(Hit { kind: "key", name: b.what.clone(), where_: format!("key {}", b.keys), mcp: None, current: None, score: s });
        }
    }
    for p in &schema.planned {
        let s = score(&p.label, &format!("{} {}", p.page, p.group));
        if s > 0 {
            hits.push(Hit {
                kind: "planned option",
                name: p.label.clone(),
                where_: format!("Configuration > Options > {} > {} (greyed: not in Catamaran yet)", p.page, p.group),
                mcp: None,
                current: None,
                score: s.saturating_sub(1).max(1),
            });
        }
    }
    hits.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.name.len().cmp(&b.name.len())));
    hits.truncate(limit);
    hits
}

/// The MCP tool that does what a command does, best first: a dedicated tool where there is one
/// (it may work with Catamaran closed, or without the window at all), else command_run (needs
/// Catamaran running), else nothing for commands AI control doesn't run.
fn tool_for_command(c: &CommandDef) -> Option<String> {
    let file_tool = |tools: &str| format!("{tools} (file tools, inside the allowed folders)");
    let tool = match c.id.as_str() {
        "hotlist" => "hotlist_list, hotlist_add, hotlist_remove (also with Catamaran closed); command_run {\"id\": \"hotlist\"} opens its menu in the window, {\"id\": \"hotlistedit\"} the dialog for its titles, submenus and order".into(),
        "help" => "shortcuts_list".into(),
        "options" => "options_describe, options_get, options_set (also with Catamaran closed)".into(),
        "brief" | "full" | "comments" | "tree" => format!("panel_view {{\"view\": \"{}\"}}", c.id),
        "sortname" | "sortext" | "sorttime" | "sortsize" | "sortcomment" => format!("panel_view {{\"sort\": \"{}\"}}", &c.id[4..]),
        "newtab" => "panel_go {\"path\": …, \"new_tab\": true}".into(),
        "copy" | "move" | "delete" | "rename" | "pack" | "unpack" => file_tool(&c.id),
        "mkdir" => file_tool("create_folder"),
        "newfile" => file_tool("create_file"),
        "attributes" => file_tool("set_attributes"),
        "editcomment" => file_tool("set_comment"),
        "sync" => file_tool("sync_scan, then sync_apply"),
        "comparefiles" => file_tool("compare_files"),
        "testarchive" => file_tool("test_archive"),
        "space" => file_tool("dir_size"),
        "spacemap" => format!("{}; command_run {{\"id\": \"spacemap\"}} shows the Space Map panel in the window", file_tool("space_map")),
        "search" => format!("{}; command_run {{\"id\": \"search\"}} opens the Search dialog in the window", file_tool("search")),
        _ if !c.runnable => return None,
        _ => format!("command_run {{\"id\": \"{}\"}} (needs Catamaran running)", c.id),
    };
    Some(tool)
}

const STOP_WORDS: &[&str] = &["the", "to", "a", "an", "of", "in", "on", "how", "do", "i", "where", "is", "turn", "set", "change", "and", "or", "for", "my", "it", "can", "what", "which"];

#[cfg(test)]
mod tests {
    use super::*;

    fn schema() -> Schema {
        serde_json::from_value(json!({
            "version": "0.1.0",
            "options": [
                { "path": "layout.status", "label": "Status bar", "page": "Layout", "pageId": "layout", "group": "Screen layout", "type": "bool", "default": true },
                { "path": "display.dirSort", "label": "Sorting folders", "page": "Display", "pageId": "display", "group": "Sorting folders", "type": "choice",
                  "choices": [{ "value": "name", "label": "Always by name" }, { "value": "files", "label": "Like files (by the sort column)" }], "default": "name" },
                { "path": "font.size", "label": "Window font size", "page": "Font", "pageId": "font", "group": "Font", "type": "number", "min": 8, "max": 24, "step": 0.5, "unit": "px", "default": 11.5 },
                { "path": "colors.light.mark", "label": "Mark (Light)", "page": "Color", "pageId": "color", "group": "Colors", "type": "color", "default": "#c00000" }
            ],
            "planned": [{ "label": "Drive buttons", "page": "Layout", "group": "Screen layout" }],
            "commands": [
                { "id": "hotlist", "title": "Directory hotlist", "key": "Ctrl+D" },
                { "id": "search", "title": "Search for files and text", "key": "Alt+F7", "dialog": true },
                { "id": "space", "title": "Calculate occupied space", "key": "" }
            ],
            "builtinKeys": [{ "keys": "Ctrl+D", "what": "Directory hotlist" }, { "keys": "Up / Down", "what": "Move the cursor" }],
            "menus": [{ "path": "Commands > Directory hotlist", "key": "Ctrl+D", "enabled": true }]
        }))
        .unwrap()
    }

    fn state() -> Map<String, Value> {
        json!({ "layout": { "status": true }, "font": { "size": 11.5 }, "keys": { "Ctrl+Q": "" } }).as_object().unwrap().clone()
    }

    #[test]
    fn options_are_checked_and_reported() {
        let s = schema();
        let changes = json!({ "layout.status": "off", "display.dirSort": "like files (by the sort column)", "font.size": 13.2, "colors.light.mark": "#0af" });
        let (plan, problems) = plan_options(&s, &state(), changes.as_object().unwrap());
        assert!(problems.is_empty(), "{problems:?}");
        let after: Vec<(&str, &Value)> = plan.iter().map(|c| (c.path.as_str(), &c.after)).collect();
        assert!(after.contains(&("layout.status", &json!(false))));
        assert!(after.contains(&("display.dirSort", &json!("files"))));
        assert!(after.contains(&("font.size", &json!(13))));
        assert!(after.contains(&("colors.light.mark", &json!("#00aaff"))));
    }

    #[test]
    fn bad_option_values_are_refused_with_reasons() {
        let s = schema();
        let changes = json!({ "font.size": 99, "display.dirSort": "random", "layout.nope": true, "Drive buttons": true, "layout.status": true });
        let (plan, problems) = plan_options(&s, &state(), changes.as_object().unwrap());
        assert!(plan.is_empty(), "unchanged and refused values make no change");
        assert_eq!(problems.len(), 4, "{problems:?}");
        assert!(problems.iter().any(|p| p.contains("between 8 and 24 px")));
        assert!(problems.iter().any(|p| p.contains("planned")));
    }

    #[test]
    fn shortcuts_are_normalized_and_overrides_reported() {
        let s = schema();
        let wanted = json!({ "ctrl+d": "search", "Alt+Shift+S": "space", "Ctrl+Q": null });
        let (keys, report) = plan_keys(&s, &state(), wanted.as_object().unwrap()).unwrap();
        assert_eq!(keys.get("Ctrl+D").map(String::as_str), Some("search"));
        assert_eq!(keys.get("Alt+Shift+S").map(String::as_str), Some("space"));
        assert!(!keys.contains_key("Ctrl+Q"), "null removes the user's own key");
        let d = report.iter().find(|c| c.key == "Ctrl+D").unwrap();
        assert!(d.overrides_builtin.iter().any(|u| u.contains("hotlist")), "{d:?}");
    }

    #[test]
    fn bad_shortcuts_are_refused() {
        let s = schema();
        let wanted = json!({ "Ctrl+Banana": "search", "Tab": "search", "Ctrl+E": "nope", "ctrl+e": "search" });
        let problems = plan_keys(&s, &state(), wanted.as_object().unwrap()).unwrap_err();
        assert_eq!(problems.len(), 4, "{problems:?}");
    }

    #[test]
    fn keymap_lists_free_commands_and_switched_off_keys() {
        let map = keymap(&schema(), &state());
        assert_eq!(map["commandsWithoutKey"], json!(["space"]));
        assert_eq!(map["switchedOff"], json!(["Ctrl+Q"]));
    }

    #[test]
    fn find_ranks_titles_first_and_says_where() {
        let s = schema();
        let hits = find(&s, &state(), "where is the hotlist", 10);
        assert_eq!(hits[0].kind, "command");
        assert!(hits.iter().any(|h| h.kind == "menu"));
        let hits = find(&s, &state(), "status bar", 10);
        assert_eq!(hits[0].name, "Status bar");
        assert_eq!(hits[0].current, Some(json!(true)));
        assert!(hits[0].where_.contains("Options > Layout"));
        let hits = find(&s, &state(), "drive buttons", 10);
        assert_eq!(hits[0].kind, "planned option");
        // A command with its own tools points to them, not to command_run.
        let hits = find(&s, &state(), "hotlist", 10);
        let mcp = hits.iter().find(|h| h.kind == "command").and_then(|h| h.mcp.clone()).unwrap();
        assert!(mcp.starts_with("hotlist_list"), "{mcp}");
        let hits = find(&s, &state(), "occupied space", 10);
        assert!(hits[0].mcp.as_deref().unwrap().starts_with("dir_size"), "{:?}", hits[0]);
    }

    #[test]
    fn paths_set_nested_values() {
        let mut st = state();
        set_path(&mut st, "colors.dark.mark", json!("#ffffff"));
        assert_eq!(get_path(&st, "colors.dark.mark"), Some(&json!("#ffffff")));
    }
}
