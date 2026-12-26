//! The settings file: `settings.toml` in the app's config folder
//! (on Windows `%APPDATA%\com.leanlink.catamaran\settings.toml`).
//!
//! Most of it is the frontend's own state (see `settings` in src/main.js), stored as it comes.
//! The `[colors]` table (Configuration > Options > Color) is typed here: it is checked on every
//! load and save, and a value that is missing or invalid falls back to its default, so a hand
//! edit can't break the colours. Light and Dark keep separate colour sets.
//! Earlier versions wrote `settings.json`; it is converted once and kept as
//! `settings.json.migrated`.

use serde::Serialize;
use serde_json::{Map, Value};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub const FILE_NAME: &str = "settings.toml";
const LEGACY_FILE_NAME: &str = "settings.json";

const HEADER: &str = "\
# Catamaran settings. Catamaran rewrites this file whenever a setting changes, so edit it while
# Catamaran is closed (Configuration > Change Settings Files Directly opens it).
# A missing or invalid colour, font or density value falls back to its default.
";

// ---------- Colour model ----------

/// Light / Dark / System, as Options > Color > "Colour mode" (the original's Dark mode list:
/// always disabled / always enabled / only when Windows apps use dark mode).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ColorMode {
    #[default]
    System,
    Light,
    Dark,
}

impl ColorMode {
    fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "system" => Some(Self::System),
            "light" => Some(Self::Light),
            "dark" => Some(Self::Dark),
            _ => None,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }
}

/// Declares `ColorSet` from one list, so the fields, their CSS tokens and their comments in
/// the file can't drift apart.
macro_rules! color_set {
    ($($field:ident => $token:literal, $comment:literal;)*) => {
        /// The colours of one mode (Light or Dark), each `#rrggbb`.
        #[derive(Clone, Debug, PartialEq, Eq, Serialize)]
        pub struct ColorSet {
            $(pub $field: String,)*
        }

        impl ColorSet {
            /// (field, CSS token in src/styles.css that it replaces, comment in the file).
            pub const FIELDS: &'static [(&'static str, &'static str, &'static str)] =
                &[$((stringify!($field), $token, $comment),)*];

            pub fn get(&self, field: &str) -> Option<&str> {
                match field {
                    $(stringify!($field) => Some(&self.$field),)*
                    _ => None,
                }
            }

            /// Takes each colour from `value` when it is a valid colour, else from `defaults`.
            fn from_value(value: Option<&Value>, defaults: &ColorSet) -> ColorSet {
                let pick = |field: &str, fallback: &str| {
                    value
                        .and_then(|v| v.get(field))
                        .and_then(Value::as_str)
                        .and_then(normalize_hex)
                        .unwrap_or_else(|| fallback.to_string())
                };
                ColorSet { $($field: pick(stringify!($field), &defaults.$field),)* }
            }
        }
    };
}

color_set! {
    font => "--list-fg", "file list text";
    background => "--list-bg", "file list background";
    background2 => "--list-bg2", "every second row (same as background: no stripes)";
    mark => "--mark-fg", "marked (selected) files";
    cursor => "--cursor-bg", "cursor bar";
    cursor_font => "--cursor-fg", "text on the cursor bar (inverted cursor only)";
    title_active_text => "--path-active-fg", "path bar of the active panel: text";
    title_active_background => "--path-active-bg", "path bar of the active panel: background";
    title_inactive_text => "--path-fg", "path bar of the inactive panel: text";
    title_inactive_background => "--path-bg", "path bar of the inactive panel: background";
}

impl ColorSet {
    fn from_list(c: [&str; 10]) -> Self {
        let s = |i: usize| c[i].to_string();
        ColorSet {
            font: s(0),
            background: s(1),
            background2: s(2),
            mark: s(3),
            cursor: s(4),
            cursor_font: s(5),
            title_active_text: s(6),
            title_active_background: s(7),
            title_inactive_text: s(8),
            title_inactive_background: s(9),
        }
    }

    /// The Light theme's own colours (the light-dark() tokens in src/styles.css; a test
    /// keeps the two in step).
    pub fn light() -> Self {
        Self::from_list([
            "#000000", "#ffffff", "#ffffff", "#c0262d", "#cce8ff", "#000000", "#000000", "#99b4d1",
            "#000000", "#bfcddb",
        ])
    }

    /// The Dark theme's own colours.
    pub fn dark() -> Self {
        Self::from_list([
            "#e6e8eb", "#1e1f22", "#1e1f22", "#ffa198", "#2f4a66", "#ffffff", "#ffffff", "#2d5a88",
            "#c9ced4", "#2f3338",
        ])
    }
}

/// Everything Options > Color edits.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ColorConfig {
    pub mode: ColorMode,
    /// The cursor is a filled bar (cursor colour, cursor font); off: an outline in the cursor colour.
    pub inverted_cursor: bool,
    /// The cursor in Windows' own selection colours instead (then the one above doesn't matter).
    pub windows_cursor: bool,
    /// Marked files are drawn on the mark colour instead of in it.
    pub inverted_selection: bool,
    pub light: ColorSet,
    pub dark: ColorSet,
}

impl Default for ColorConfig {
    fn default() -> Self {
        ColorConfig {
            mode: ColorMode::System,
            inverted_cursor: true,
            windows_cursor: false,
            inverted_selection: false,
            light: ColorSet::light(),
            dark: ColorSet::dark(),
        }
    }
}

impl ColorConfig {
    /// Reads the `colors` object, taking the default for anything missing or invalid.
    pub fn from_value(value: Option<&Value>) -> Self {
        let d = Self::default();
        let get = |key: &str| value.and_then(|v| v.get(key));
        ColorConfig {
            mode: get("mode").and_then(Value::as_str).and_then(ColorMode::parse).unwrap_or(d.mode),
            inverted_cursor: get("inverted_cursor").and_then(Value::as_bool).unwrap_or(d.inverted_cursor),
            windows_cursor: get("windows_cursor").and_then(Value::as_bool).unwrap_or(d.windows_cursor),
            inverted_selection: get("inverted_selection")
                .and_then(Value::as_bool)
                .unwrap_or(d.inverted_selection),
            light: ColorSet::from_value(get("light"), &d.light),
            dark: ColorSet::from_value(get("dark"), &d.dark),
        }
    }

    /// The `[colors]` tables, with a comment on every line. Every value is a checked colour,
    /// a bool or a fixed word, so no quoting is needed.
    fn to_toml(&self) -> String {
        let mut out = String::from(
            "[colors]\n\
             # Configuration > Options > Color. mode: \"system\" (follow Windows), \"light\" or \"dark\".\n",
        );
        out += &format!("mode = \"{}\"\n", self.mode.as_str());
        out += &line("inverted_cursor", &self.inverted_cursor.to_string(), "filled cursor bar; false: an outline in the cursor colour");
        out += &line("windows_cursor", &self.windows_cursor.to_string(), "cursor in Windows' selection colours");
        out += &line("inverted_selection", &self.inverted_selection.to_string(), "marked files drawn on the mark colour");
        for (name, set) in [("light", &self.light), ("dark", &self.dark)] {
            out += &format!("\n# Colours used in {} mode (#rrggbb).\n[colors.{name}]\n", if name == "light" { "Light" } else { "Dark" });
            for (field, _, comment) in ColorSet::FIELDS {
                out += &line(field, &format!("\"{}\"", set.get(field).unwrap_or_default()), comment);
            }
        }
        out
    }
}

// ---------- Font ----------

/// Fonts of the main window (Configuration > Options > Font): one family, and sizes in CSS
/// pixels, in half-pixel steps, for the window (menus, bars, headers, dialogs) and for the file
/// lists. The defaults are the original's compact look: its 8.5–9 pt list font is 11.5 px here.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct FontConfig {
    pub family: String,
    pub size: f64,
    pub list_size: f64,
}

impl FontConfig {
    pub const DEFAULT_FAMILY: &'static str = "Segoe UI";
    pub const DEFAULT_SIZE: f64 = 11.5;
    pub const SIZES: std::ops::RangeInclusive<f64> = 9.0..=20.0;
    pub const LIST_SIZES: std::ops::RangeInclusive<f64> = 9.0..=24.0;
    /// The list size of earlier versions' default (`display.fontSize`), not carried over.
    const OLD_DEFAULT_LIST_SIZE: u64 = 13;
    /// The default of both sizes before the `[density]` table existed: a file without
    /// `[density]` that still has it was never chosen, so it takes the new default.
    const PREVIOUS_DEFAULT_SIZE: f64 = 12.0;
}

impl Default for FontConfig {
    fn default() -> Self {
        FontConfig { family: Self::DEFAULT_FAMILY.into(), size: Self::DEFAULT_SIZE, list_size: Self::DEFAULT_SIZE }
    }
}

/// A size in half-pixel steps within `range` (12, 11.5; not 11.3), else `None`.
fn half_step(v: Option<&Value>, range: &std::ops::RangeInclusive<f64>) -> Option<f64> {
    v.and_then(Value::as_f64).filter(|n| range.contains(n) && (n * 2.0).fract() == 0.0)
}

/// `12` rather than `12.0` for whole sizes, so the file reads as it did.
fn px(n: f64) -> String {
    if n.fract() == 0.0 { format!("{n:.0}") } else { n.to_string() }
}

/// A font family name as typed (`Segoe UI`, `Tahoma`, `MS Sans Serif`): letters, digits,
/// spaces, `-`, `_` and `.`, 1–64 characters. Anything else (quotes, `;`, braces) could break
/// out of the CSS it is put into, so it is refused.
pub fn check_family(text: &str) -> Option<String> {
    let t = text.trim();
    let ok = !t.is_empty()
        && t.chars().count() <= 64
        && t.chars().all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.'));
    ok.then(|| t.split_whitespace().collect::<Vec<_>>().join(" "))
}

impl FontConfig {
    /// Reads the `font` object, taking the default for anything missing or invalid. Without a
    /// `font` table, a list size chosen in an earlier version (`display.fontSize`, if not its
    /// old default) is taken over.
    pub fn from_value(value: Option<&Value>, legacy_list_size: Option<&Value>) -> Self {
        let d = Self::default();
        let get = |key: &str| value.and_then(|v| v.get(key));
        let legacy = legacy_list_size.filter(|v| value.is_none() && v.as_u64() != Some(Self::OLD_DEFAULT_LIST_SIZE));
        FontConfig {
            family: get("family").and_then(Value::as_str).and_then(check_family).unwrap_or(d.family),
            size: half_step(get("size"), &Self::SIZES).unwrap_or(d.size),
            list_size: half_step(get("list_size"), &Self::LIST_SIZES)
                .or_else(|| half_step(legacy, &Self::LIST_SIZES))
                .unwrap_or(d.list_size),
        }
    }

    /// The commented `[font]` table. The family is checked (no quotes), so it needs no escaping.
    fn to_toml(&self) -> String {
        let mut out = String::from("[font]\n# Configuration > Options > Font. Sizes in pixels, half steps allowed (11.5).\n");
        out += &line("family", &format!("\"{}\"", self.family), "main window, menus and file lists");
        out += &line("size", &px(self.size), &format!("menus, bars, headers, dialogs ({}-{})", px(*Self::SIZES.start()), px(*Self::SIZES.end())));
        out += &line("list_size", &px(self.list_size), &format!("file lists ({}-{})", px(*Self::LIST_SIZES.start()), px(*Self::LIST_SIZES.end())));
        out
    }
}

// ---------- Density ----------

/// Heights of the main window in CSS pixels (Configuration > Options > Font, "Density"): file
/// list rows, and the bars. main.js turns them into the `--row-h` and bar tokens at the top of
/// styles.css; every bar follows `bar_height` (menu bar = bar, button bar = bar + 6, drive row =
/// bar + 2, path, column header, status, command line and F-key bar = bar). Never lower than
/// the font needs (main.js `fontVars`). The defaults fit as many rows as the original (rows of
/// 17 px = its 21 physical pixels at 125 %).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DensityConfig {
    pub row_height: u32,
    pub bar_height: u32,
}

impl DensityConfig {
    pub const DEFAULT_ROW_HEIGHT: u32 = 17;
    pub const DEFAULT_BAR_HEIGHT: u32 = 20;
    pub const ROW_HEIGHTS: std::ops::RangeInclusive<u32> = 14..=40;
    pub const BAR_HEIGHTS: std::ops::RangeInclusive<u32> = 16..=40;

    pub fn from_value(value: Option<&Value>) -> Self {
        let get = |key: &str, range: &std::ops::RangeInclusive<u32>| {
            value
                .and_then(|v| v.get(key))
                .and_then(Value::as_u64)
                .and_then(|n| u32::try_from(n).ok())
                .filter(|n| range.contains(n))
        };
        DensityConfig {
            row_height: get("row_height", &Self::ROW_HEIGHTS).unwrap_or(Self::DEFAULT_ROW_HEIGHT),
            bar_height: get("bar_height", &Self::BAR_HEIGHTS).unwrap_or(Self::DEFAULT_BAR_HEIGHT),
        }
    }

    fn to_toml(&self) -> String {
        let mut out = String::from("[density]\n# Heights in pixels; never lower than the font needs.\n");
        out += &line("row_height", &self.row_height.to_string(), &format!("file list rows ({}-{})", Self::ROW_HEIGHTS.start(), Self::ROW_HEIGHTS.end()));
        out += &line("bar_height", &self.bar_height.to_string(), &format!("menu, path, column header, status, command line, F-key bars ({}-{})", Self::BAR_HEIGHTS.start(), Self::BAR_HEIGHTS.end()));
        out
    }
}

impl Default for DensityConfig {
    fn default() -> Self {
        DensityConfig { row_height: Self::DEFAULT_ROW_HEIGHT, bar_height: Self::DEFAULT_BAR_HEIGHT }
    }
}

fn line(key: &str, value: &str, comment: &str) -> String {
    format!("{:<36}# {comment}\n", format!("{key} = {value}"))
}

/// `#rgb` or `#rrggbb` (any case) as lowercase `#rrggbb`; anything else is not a colour.
pub fn normalize_hex(text: &str) -> Option<String> {
    let hex = text.trim().strip_prefix('#')?;
    if !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let full = match hex.len() {
        3 => hex.chars().flat_map(|c| [c, c]).collect(),
        6 => hex.to_string(),
        _ => return None,
    };
    Some(format!("#{}", full.to_ascii_lowercase()))
}

// ---------- Settings document ----------

/// The settings as the frontend sees them: its own keys, plus a complete, checked `colors`
/// `font` and `density` (`display.fontSize` of earlier versions moves into `font.list_size`).
pub fn normalize(mut settings: Map<String, Value>) -> Map<String, Value> {
    let colors = ColorConfig::from_value(settings.get("colors"));
    settings.insert("colors".into(), serde_json::to_value(colors).expect("colours serialize"));
    let legacy = match settings.get_mut("display") {
        Some(Value::Object(display)) => display.remove("fontSize"),
        _ => None,
    };
    // A file from before [density] still holding the previous default sizes never chose them:
    // they take the new compact default.
    if !settings.contains_key("density") {
        if let Some(Value::Object(font)) = settings.get_mut("font") {
            font.retain(|key, v| !(matches!(key.as_str(), "size" | "list_size") && v.as_f64() == Some(FontConfig::PREVIOUS_DEFAULT_SIZE)));
        }
    }
    let font = FontConfig::from_value(settings.get("font"), legacy.as_ref());
    settings.insert("font".into(), serde_json::to_value(font).expect("font serializes"));
    let density = DensityConfig::from_value(settings.get("density"));
    settings.insert("density".into(), serde_json::to_value(density).expect("density serializes"));
    settings
}

/// The file's text: the frontend's keys (TOML has no null, so nulls are left out; the
/// frontend's defaults fill them in again) followed by the commented `[font]`, `[density]` and
/// `[colors]` tables.
pub fn to_toml(settings: &Map<String, Value>) -> Result<String, String> {
    let settings = normalize(settings.clone());
    let colors = ColorConfig::from_value(settings.get("colors"));
    let font = FontConfig::from_value(settings.get("font"), None);
    let density = DensityConfig::from_value(settings.get("density"));
    let mut rest = settings;
    rest.remove("colors");
    rest.remove("font");
    rest.remove("density");
    let rest = toml::Value::try_from(strip_nulls(Value::Object(rest))).map_err(|e| e.to_string())?;
    let body = toml::to_string(&rest).map_err(|e| e.to_string())?;
    Ok(format!("{HEADER}\n{body}\n{}\n{}\n{}", font.to_toml(), density.to_toml(), colors.to_toml()))
}

/// Parses the file's text. Colours are checked; other keys are passed on as they are.
pub fn from_toml(text: &str) -> Result<Map<String, Value>, String> {
    let table: toml::Table = text.parse().map_err(|e: toml::de::Error| e.to_string())?;
    match serde_json::to_value(table).map_err(|e| e.to_string())? {
        Value::Object(map) => Ok(normalize(map)),
        _ => Err("Settings must be a table".into()),
    }
}

fn strip_nulls(value: Value) -> Value {
    match value {
        Value::Object(map) => Value::Object(
            map.into_iter().filter(|(_, v)| !v.is_null()).map(|(k, v)| (k, strip_nulls(v))).collect(),
        ),
        Value::Array(items) => Value::Array(items.into_iter().filter(|v| !v.is_null()).map(strip_nulls).collect()),
        other => other,
    }
}

/// settings.json of earlier versions: `theme` ("light" / "dark" / null) becomes `colors.mode`,
/// and a mark or cursor colour chosen in Options goes into both colour sets (it applied to
/// both modes then), with black or white cursor text, whichever reads better.
fn migrate_legacy(mut map: Map<String, Value>) -> Map<String, Value> {
    let mut colors = Map::new();
    if let Some(Value::String(theme)) = map.remove("theme") {
        colors.insert("mode".into(), Value::String(theme));
    }
    let mut chosen = Map::new();
    if let Some(Value::Object(display)) = map.get_mut("display") {
        if let Some(mark) = display.remove("markColor").as_ref().and_then(Value::as_str).and_then(normalize_hex) {
            chosen.insert("mark".into(), Value::String(mark));
        }
        if let Some(cursor) = display.remove("cursorColor").as_ref().and_then(Value::as_str).and_then(normalize_hex) {
            let text = if luminance(&cursor) > 0.35 { "#000000" } else { "#ffffff" };
            chosen.insert("cursor".into(), Value::String(cursor));
            chosen.insert("cursor_font".into(), Value::String(text.into()));
        }
    }
    if !chosen.is_empty() {
        colors.insert("light".into(), Value::Object(chosen.clone()));
        colors.insert("dark".into(), Value::Object(chosen));
    }
    map.insert("colors".into(), Value::Object(colors));
    normalize(map)
}

/// Relative luminance (WCAG) of a checked `#rrggbb` colour, 0 (black) … 1 (white).
fn luminance(hex: &str) -> f64 {
    let channel = |i: usize| {
        let v = u8::from_str_radix(&hex[i..i + 2], 16).unwrap_or(128) as f64 / 255.0;
        if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * channel(1) + 0.7152 * channel(3) + 0.0722 * channel(5)
}

// ---------- Files ----------

/// The app's identifier (tauri.conf.json); its config folder is named after it.
pub const APP_IDENTIFIER: &str = "com.leanlink.catamaran";

/// Where the app keeps `settings.toml` when nothing else says: `%APPDATA%\com.leanlink.catamaran`
/// on Windows, `$XDG_CONFIG_HOME/com.leanlink.catamaran` (or `~/.config/…`) elsewhere. The app
/// itself asks Tauri, which gives the same folder; the MCP server, which has no Tauri, uses this.
pub fn default_config_dir() -> Option<PathBuf> {
    let base = if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
    }?;
    Some(base.join(APP_IDENTIFIER))
}

/// The identifier the program had before it was renamed to Catamaran (it was called DualPane).
pub const PREVIOUS_IDENTIFIER: &str = "com.leanlink.dualpane";

/// Takes over the settings kept under the program's earlier name, once: when `dir` (the folder
/// named after `APP_IDENTIFIER`) has no settings file yet and the earlier name's folder beside it
/// has one, everything in that folder is copied. The old folder is left as it was. A folder with
/// another name (`--config-dir`) is never filled. Says whether the settings were taken over.
pub fn adopt_previous_config(dir: &Path) -> bool {
    if dir.file_name() != Some(std::ffi::OsStr::new(APP_IDENTIFIER)) || dir.join(FILE_NAME).exists() {
        return false;
    }
    let Some(old) = dir.parent().map(|p| p.join(PREVIOUS_IDENTIFIER)) else { return false };
    if !old.join(FILE_NAME).is_file() {
        return false;
    }
    // The settings file last: if copying stops halfway, the next start tries again.
    copy_tree(&old, dir, Some(std::ffi::OsStr::new(FILE_NAME))).and_then(|()| fs::copy(old.join(FILE_NAME), dir.join(FILE_NAME))).is_ok()
}

/// Copies a folder's files and folders, leaving alone what is already there. `skip` names a file
/// directly in `from` that isn't copied.
fn copy_tree(from: &Path, to: &Path, skip: Option<&std::ffi::OsStr>) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        if skip == Some(entry.file_name().as_os_str()) {
            continue;
        }
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_tree(&entry.path(), &target, None)?;
        } else if !target.exists() {
            fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

/// Reads `settings.toml` from `dir`. Missing: converts an old `settings.json` if there is one,
/// else the defaults. Damaged: kept as `settings.toml.bad`, defaults returned, so a bad edit
/// never stops the app from starting. The result always has a complete `colors`.
pub fn read_settings(dir: &Path) -> Result<Map<String, Value>, String> {
    let path = dir.join(FILE_NAME);
    match fs::read_to_string(&path) {
        Ok(text) => Ok(from_toml(&text).unwrap_or_else(|_| {
            let _ = fs::copy(&path, path.with_extension("toml.bad"));
            normalize(Map::new())
        })),
        Err(e) if e.kind() == io::ErrorKind::NotFound => read_legacy(dir),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

fn read_legacy(dir: &Path) -> Result<Map<String, Value>, String> {
    let legacy = dir.join(LEGACY_FILE_NAME);
    let Ok(text) = fs::read_to_string(&legacy) else {
        return Ok(normalize(Map::new()));
    };
    let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&text) else {
        let _ = fs::copy(&legacy, legacy.with_extension("json.bad"));
        return Ok(normalize(Map::new()));
    };
    let settings = migrate_legacy(map);
    write_settings(dir, &Value::Object(settings.clone()))?;
    let _ = fs::rename(&legacy, legacy.with_extension("json.migrated"));
    Ok(settings)
}

/// Writes `settings.toml` in `dir` through a temporary file renamed over the old one, so a
/// crash mid-write can't leave half a settings file.
pub fn write_settings(dir: &Path, settings: &Value) -> Result<(), String> {
    let Value::Object(map) = settings else {
        return Err("Settings must be an object".into());
    };
    let path = dir.join(FILE_NAME);
    let fail = |e: io::Error| format!("{}: {e}", path.display());
    let text = to_toml(map)?;
    fs::create_dir_all(dir).map_err(fail)?;
    let tmp = path.with_extension("toml.tmp");
    fs::write(&tmp, text).map_err(fail)?;
    fs::rename(&tmp, &path).map_err(fail)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("catamaran-settings-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    fn obj(v: Value) -> Map<String, Value> {
        match v {
            Value::Object(m) => m,
            _ => panic!("not an object"),
        }
    }

    fn colors_of(map: &Map<String, Value>) -> ColorConfig {
        ColorConfig::from_value(map.get("colors"))
    }

    fn font_of(map: &Map<String, Value>) -> FontConfig {
        FontConfig::from_value(map.get("font"), None)
    }

    #[test]
    fn settings_of_the_earlier_name_are_taken_over_once() {
        let base = scratch("adopt");
        let (old, new) = (base.join(PREVIOUS_IDENTIFIER), base.join(APP_IDENTIFIER));
        fs::create_dir_all(old.join("languages")).unwrap();
        fs::write(old.join(FILE_NAME), "showHidden = true\n").unwrap();
        fs::write(old.join("languages").join("nl.json"), "{}").unwrap();
        // A folder with another name is never filled from the old one.
        assert!(!adopt_previous_config(&base.join("elsewhere")));
        assert!(!base.join("elsewhere").exists());
        assert!(adopt_previous_config(&new));
        assert_eq!(fs::read_to_string(new.join(FILE_NAME)).unwrap(), "showHidden = true\n");
        assert!(new.join("languages").join("nl.json").is_file());
        assert!(old.join(FILE_NAME).is_file(), "the old folder is left as it was");
        // Not a second time: what the new folder holds now stays.
        fs::write(new.join(FILE_NAME), "showHidden = false\n").unwrap();
        assert!(!adopt_previous_config(&new));
        assert_eq!(fs::read_to_string(new.join(FILE_NAME)).unwrap(), "showHidden = false\n");
        // Nothing to take over: nothing is made.
        let alone = scratch("adopt-none").join(APP_IDENTIFIER);
        assert!(!adopt_previous_config(&alone));
        assert!(!alone.exists());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn font_is_in_the_file_and_checked() {
        // A fresh file: compact defaults (11.5 px, Segoe UI), written as a commented [font] table.
        let fresh = normalize(Map::new());
        assert_eq!(font_of(&fresh), FontConfig::default());
        assert_eq!(FontConfig::default().size, 11.5);
        let text = to_toml(&fresh).unwrap();
        assert!(text.contains("[font]"), "{text}");
        assert!(text.lines().any(|l| l.starts_with("family = \"Segoe UI\"") && l.contains('#')), "{text}");
        assert!(text.lines().any(|l| l.starts_with("size = 11.5 ")), "{text}");
        assert!(text.lines().any(|l| l.starts_with("list_size = 11.5 ")), "{text}");

        // Chosen values survive a round trip; whole sizes are written without ".0".
        let chosen = obj(json!({ "font": { "family": "Tahoma", "size": 11, "list_size": 13.5 }, "density": {} }));
        let text = to_toml(&chosen).unwrap();
        assert!(text.lines().any(|l| l.starts_with("size = 11 ")), "{text}");
        let back = from_toml(&text).unwrap();
        assert_eq!(font_of(&back), FontConfig { family: "Tahoma".into(), size: 11.0, list_size: 13.5 });

        // Hand edits: each bad value falls back on its own (also sizes between half steps).
        let bad = from_toml("[font]\nfamily = \"x; } body { display:none\"\nsize = 400\nlist_size = 14\n").unwrap();
        assert_eq!(font_of(&bad), FontConfig { family: "Segoe UI".into(), size: 11.5, list_size: 14.0 });
        let bad = from_toml("[font]\nfamily = \"  MS   Sans Serif \"\nsize = \"big\"\nlist_size = 11.3\n").unwrap();
        assert_eq!(font_of(&bad), FontConfig { family: "MS Sans Serif".into(), size: 11.5, list_size: 11.5 });
        for wrong in ["", "   ", "\"Arial\"", "a'b", "Comic\\Sans", &"x".repeat(65)] {
            assert_eq!(check_family(wrong), None, "{wrong}");
        }
    }

    fn density_of(map: &Map<String, Value>) -> DensityConfig {
        DensityConfig::from_value(map.get("density"))
    }

    #[test]
    fn density_is_in_the_file_and_checked() {
        // Fresh: rows of 17 px and bars of 20 px, as a commented [density] table.
        let fresh = normalize(Map::new());
        assert_eq!(density_of(&fresh), DensityConfig { row_height: 17, bar_height: 20 });
        let text = to_toml(&fresh).unwrap();
        assert!(text.contains("[density]"), "{text}");
        assert!(text.lines().any(|l| l.starts_with("row_height = 17 ") && l.contains('#')), "{text}");
        assert!(text.lines().any(|l| l.starts_with("bar_height = 20 ") && l.contains('#')), "{text}");

        // Chosen values survive; bad ones fall back each on its own.
        let back = from_toml(&to_toml(&obj(json!({ "density": { "row_height": 21, "bar_height": 24 } }))).unwrap()).unwrap();
        assert_eq!(density_of(&back), DensityConfig { row_height: 21, bar_height: 24 });
        let bad = from_toml("[density]\nrow_height = 3\nbar_height = \"tall\"\n").unwrap();
        assert_eq!(density_of(&bad), DensityConfig::default());
        let bad = from_toml("[density]\nrow_height = 16\nbar_height = 99\n").unwrap();
        assert_eq!(density_of(&bad), DensityConfig { row_height: 16, bar_height: 20 });
    }

    #[test]
    fn files_from_before_density_take_the_compact_default() {
        // The previous build wrote its defaults (12 / 12) and no [density]: those become 11.5.
        let old = from_toml("[font]\nfamily = \"Segoe UI\"\nsize = 12\nlist_size = 12\n").unwrap();
        assert_eq!(font_of(&old), FontConfig::default());
        assert_eq!(density_of(&old), DensityConfig::default());
        // A size chosen then (not the default) is kept.
        let chosen = from_toml("[font]\nsize = 14\nlist_size = 12\n").unwrap();
        assert_eq!((font_of(&chosen).size, font_of(&chosen).list_size), (14.0, 11.5));
        // Once [density] exists, 12 is a choice and stays.
        let now = from_toml("[font]\nsize = 12\nlist_size = 12\n[density]\nrow_height = 17\n").unwrap();
        assert_eq!((font_of(&now).size, font_of(&now).list_size), (12.0, 12.0));
        // Saving and loading again doesn't undo a chosen 12.
        let again = from_toml(&to_toml(&now).unwrap()).unwrap();
        assert_eq!(font_of(&again).list_size, 12.0);
    }

    #[test]
    fn earlier_list_font_size_moves_into_font() {
        // A size the user chose (14) is kept; the old default (13) gives way to the new default.
        let chosen = normalize(obj(json!({ "display": { "fontSize": 14, "dateFormat": "ymd" } })));
        assert_eq!(font_of(&chosen).list_size, 14.0);
        assert_eq!(chosen["display"], json!({ "dateFormat": "ymd" }), "fontSize moved out of display");
        let old_default = normalize(obj(json!({ "display": { "fontSize": 13 } })));
        assert_eq!(font_of(&old_default).list_size, FontConfig::DEFAULT_SIZE);
        // Once there is a [font] table it wins over a stray display.fontSize.
        let both = normalize(obj(json!({ "font": { "list_size": 11 }, "display": { "fontSize": 18 } })));
        assert_eq!(font_of(&both).list_size, 11.0);
    }

    #[test]
    fn font_and_density_defaults_match_the_stylesheet_and_frontend() {
        let css = include_str!("../../../src/styles.css");
        let d = FontConfig::default();
        assert!(css.contains(&format!("--ui-font-size: {}px;", px(d.size))), "styles.css --ui-font-size");
        assert!(css.contains(&format!("--list-font: {}px;", px(d.list_size))), "styles.css --list-font");
        assert!(css.contains(&format!("--ui-font-family: \"{}\"", d.family)), "styles.css --ui-font-family");
        let n = DensityConfig::default();
        assert!(css.contains(&format!("--row-h: {}px;", n.row_height)), "styles.css --row-h");
        assert!(css.contains(&format!("--bar-h: {}px;", n.bar_height)), "styles.css --bar-h");
        let js = include_str!("../../../src/main.js");
        let font = format!("font: {{ family: \"{}\", size: {}, list_size: {} }}", d.family, px(d.size), px(d.list_size));
        assert!(js.contains(&font), "main.js settings.font default: {font}");
        let density = format!("density: {{ row_height: {}, bar_height: {} }}", n.row_height, n.bar_height);
        assert!(js.contains(&density), "main.js settings.density default: {density}");
    }

    #[test]
    fn colour_values_are_checked() {
        assert_eq!(normalize_hex("#ABC").as_deref(), Some("#aabbcc"));
        assert_eq!(normalize_hex(" #12aB9f ").as_deref(), Some("#12ab9f"));
        for bad in ["red", "#12345", "#ggg", "123456", "", "#1234567"] {
            assert_eq!(normalize_hex(bad), None, "{bad}");
        }
    }

    #[test]
    fn toml_round_trip_keeps_every_value() {
        let mut colors = ColorConfig::default();
        colors.mode = ColorMode::Dark;
        colors.inverted_cursor = false;
        colors.inverted_selection = true;
        colors.dark.background2 = "#25272b".into();
        colors.dark.title_active_background = "#3366aa".into();
        colors.light.mark = "#0000ff".into();
        let settings = obj(json!({
            "showHidden": true,
            "activeSide": "right",
            "hotlist": ["C:\\", "D:\\Projects"],
            "buttonBar": ["reread", "-", "view"],
            "buttonBarVersion": 2,
            "panels": { "left": { "path": "C:\\Users", "sort": { "by": "size", "desc": true },
                "tabs": [{ "path": "C:\\", "mask": "*.*", "back": [] }, { "path": "D:\\", "mask": "*.rs", "back": ["D:\\x"] }] } },
            "layout": { "buttonBar": true, "fkeys": false },
            "display": { "fontSize": 14, "dateFormat": "ymd" },
            "ignore": { "enabled": false, "list": "Thumbs.db\n*.tmp" },
            "colors": serde_json::to_value(&colors).unwrap(),
        }));

        let text = to_toml(&settings).unwrap();
        let back = from_toml(&text).unwrap();
        assert_eq!(back, normalize(settings.clone()));
        assert_eq!(colors_of(&back), colors);

        // Human-readable: commented colour tables, one value per line.
        assert!(text.starts_with("# Catamaran settings."), "{text}");
        assert!(text.contains("[colors.light]") && text.contains("[colors.dark]"), "{text}");
        assert!(text.contains("mode = \"dark\""), "{text}");
        assert!(text.lines().any(|l| l.starts_with("background2 = \"#25272b\"") && l.contains("# every second row")), "{text}");
    }

    #[test]
    fn a_hotlist_with_titles_and_submenus_survives_the_file() {
        let settings = obj(json!({
            "showHidden": false,
            "hotlist": [
                { "path": "C:\\Projects", "title": "&Work" },
                { "title": "Photos" },
                { "path": "D:\\Media\\2025", "depth": 1, "target": "E:\\Backup" },
                { "sep": true, "depth": 1 },
                { "path": "C:\\Users" },
            ],
        }));
        let text = to_toml(&settings).unwrap();
        let back = from_toml(&text).unwrap();
        assert_eq!(back["hotlist"], settings["hotlist"], "{text}");
        assert_eq!(back["showHidden"], json!(false), "{text}");
    }

    #[test]
    fn missing_and_invalid_values_fall_back_to_defaults() {
        // Empty file: every colour is the default.
        let empty = from_toml("").unwrap();
        assert_eq!(colors_of(&empty), ColorConfig::default());

        // Partial and invalid: valid values are kept, the rest falls back, and the other set
        // is untouched.
        let text = r##"
            showHidden = true
            [colors]
            mode = "purple"
            inverted_cursor = "yes"
            inverted_selection = true
            [colors.dark]
            mark = "#ABC"
            font = "red"
            cursor = 42
        "##;
        let map = from_toml(text).unwrap();
        let c = colors_of(&map);
        assert_eq!(c.mode, ColorMode::System);
        assert!(c.inverted_cursor);
        assert!(c.inverted_selection);
        assert_eq!(c.dark.mark, "#aabbcc");
        assert_eq!(c.dark.font, ColorSet::dark().font);
        assert_eq!(c.dark.cursor, ColorSet::dark().cursor);
        assert_eq!(c.light, ColorSet::light());
        assert_eq!(map["showHidden"], json!(true));
        // What the frontend gets is complete and clean.
        assert_eq!(map["colors"]["dark"]["font"], json!("#e6e8eb"));
        assert_eq!(map["colors"]["mode"], json!("system"));
    }

    #[test]
    fn light_and_dark_sets_are_independent() {
        let mut settings = normalize(Map::new());
        settings["colors"]["dark"]["background"] = json!("#000000");
        let back = from_toml(&to_toml(&settings).unwrap()).unwrap();
        let c = colors_of(&back);
        assert_eq!(c.dark.background, "#000000");
        assert_eq!(c.light, ColorSet::light());
    }

    #[test]
    fn nulls_are_left_out() {
        let settings = obj(json!({ "theme": null, "list": ["a", null, "b"], "nested": { "x": null, "y": 1 } }));
        let back = from_toml(&to_toml(&settings).unwrap()).unwrap();
        assert!(!back.contains_key("theme"));
        assert_eq!(back["list"], json!(["a", "b"]));
        assert_eq!(back["nested"], json!({ "y": 1 }));
    }

    #[test]
    fn files_missing_written_and_damaged() {
        let dir = scratch("files").join("nested");
        let file = dir.join(FILE_NAME);
        assert_eq!(read_settings(&dir).unwrap(), normalize(Map::new()));
        assert!(!file.exists(), "reading alone writes nothing");

        let value = json!({ "showHidden": true, "panels": { "left": { "path": "C:\\" } } });
        write_settings(&dir, &value).unwrap();
        assert_eq!(read_settings(&dir).unwrap(), normalize(obj(value)));
        assert!(!file.with_extension("toml.tmp").exists());

        fs::write(&file, "showHidden = [ not toml").unwrap();
        assert_eq!(read_settings(&dir).unwrap(), normalize(Map::new()));
        assert_eq!(fs::read_to_string(file.with_extension("toml.bad")).unwrap(), "showHidden = [ not toml");

        assert!(write_settings(&dir, &json!([1, 2])).is_err());
        fs::remove_dir_all(dir.parent().unwrap()).unwrap();
    }

    #[test]
    fn old_settings_json_is_converted_once() {
        let dir = scratch("legacy");
        fs::create_dir_all(&dir).unwrap();
        let old = json!({
            "theme": "dark",
            "showHidden": true,
            "display": { "fontSize": 15, "markColor": "#00AA00", "cursorColor": "#202020" },
        });
        fs::write(dir.join(LEGACY_FILE_NAME), old.to_string()).unwrap();

        let map = read_settings(&dir).unwrap();
        let c = colors_of(&map);
        assert_eq!(c.mode, ColorMode::Dark);
        for set in [&c.light, &c.dark] {
            assert_eq!(set.mark, "#00aa00");
            assert_eq!(set.cursor, "#202020");
            assert_eq!(set.cursor_font, "#ffffff");
        }
        assert_eq!(c.light.background, ColorSet::light().background);
        assert!(!map.contains_key("theme"));
        // The list font size moved into [font].
        assert_eq!(map["display"], json!({}));
        assert_eq!(FontConfig::from_value(map.get("font"), None).list_size, 15.0);
        assert!(dir.join(FILE_NAME).exists());
        assert!(!dir.join(LEGACY_FILE_NAME).exists());
        assert!(dir.join("settings.json.migrated").exists());
        assert_eq!(read_settings(&dir).unwrap(), map);
        fs::remove_dir_all(&dir).unwrap();
    }

    /// The defaults here are the theme's own colours in src/styles.css, so "Reset to defaults"
    /// (which the frontend reads from the CSS) and a fresh settings file agree.
    #[test]
    fn defaults_match_the_stylesheet() {
        let css = include_str!("../../../src/styles.css");
        let token = |name: &str| -> (String, String) {
            let start = css.find(&format!("  {name}: light-dark(")).unwrap_or_else(|| panic!("{name} not in styles.css"));
            let rest = &css[start + name.len() + 15..];
            let inner = &rest[..rest.find(')').unwrap()];
            let (l, d) = inner.split_once(',').unwrap();
            (normalize_hex(l).unwrap(), normalize_hex(d).unwrap())
        };
        let (light, dark) = (ColorSet::light(), ColorSet::dark());
        for (field, css_token, _) in ColorSet::FIELDS {
            let (l, d) = token(css_token);
            assert_eq!(light.get(field).unwrap(), l, "light {field} ({css_token})");
            assert_eq!(dark.get(field).unwrap(), d, "dark {field} ({css_token})");
        }
    }
}
