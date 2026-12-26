//! Configuration > Import from Total Commander: what one of its settings files holds.
//!
//! Total Commander keeps its settings in an INI file (usually `wincmd.ini`) and each button
//! bar in a file of its own (`*.bar`, the same INI format). This module reads **one** such
//! file, the one the user picked, and says what it found in a neutral form; what Catamaran
//! takes from it is decided in `src/tcimport.js`.
//!
//! It only ever reads, and only that file: a button bar or a section that the file says is
//! kept elsewhere is named in the answer, not opened. Nothing here writes.

use serde::Serialize;
use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::Path;

/// Largest file that is read. Total Commander's own files are a few hundred KB at most.
pub const MAX_BYTES: u64 = 8 * 1024 * 1024;

/// Most entries of one kind that are handed on (a damaged file can't flood the window).
pub const MAX_ENTRIES: usize = 2000;

/// An entry of the directory hotlist or of the Start menu.
#[derive(Serialize, Debug, Default, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MenuItem {
    /// As written, with `&` before the underlined letter.
    pub title: String,
    /// How deep in submenus the entry stands (0: the menu itself).
    pub depth: u8,
    pub command: String,
    pub params: String,
    /// Start menu: the start folder. Hotlist: the folder for the other panel.
    pub dir: String,
    /// A separator line (no title, no command).
    pub sep: bool,
    /// The head of a submenu: the deeper entries after it belong to it.
    pub submenu: bool,
}

/// A button of a button bar.
#[derive(Serialize, Debug, Default, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BarButton {
    pub command: String,
    pub params: String,
    pub dir: String,
    /// The tooltip.
    pub tip: String,
    pub sep: bool,
}

/// A key of the user's own: `key` as the file writes it ("CS+F5"), `command` its command.
#[derive(Serialize, Debug, Default, Clone, PartialEq)]
pub struct Shortcut {
    pub key: String,
    pub command: String,
}

/// A section the file doesn't hold itself.
#[derive(Serialize, Debug, Default, Clone, PartialEq)]
pub struct Elsewhere {
    pub section: String,
    pub file: String,
}

/// What a file holds.
#[derive(Serialize, Debug, Default, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Found {
    /// "settings" (a settings file), "bar" (a button bar file) or "unknown" (neither).
    pub kind: String,
    /// The file's size in bytes and how many sections it has.
    pub size: u64,
    pub sections: usize,
    /// `[DirMenu]`: the directory hotlist.
    pub hotlist: Vec<MenuItem>,
    /// `[user]`: the Start menu.
    pub start_menu: Vec<MenuItem>,
    /// The buttons, when the file is a button bar.
    pub bar: Vec<BarButton>,
    /// The button bar file a settings file names, as written (it may hold `%COMMANDER_PATH%`).
    pub bar_file: String,
    /// `[Shortcuts]` and `[ShortcutsWin]`.
    pub shortcuts: Vec<Shortcut>,
    /// `[Command line history]`, newest first.
    pub command_lines: Vec<String>,
    /// `[Configuration] ShowHiddenSystem`, when the file says.
    pub show_hidden: Option<bool>,
    /// Sections kept in another file (`RedirectSection=`): named here, never opened.
    pub elsewhere: Vec<Elsewhere>,
    /// Entries left out because there were more than `MAX_ENTRIES` of a kind.
    pub cut: usize,
}

/// Text from the file's bytes: UTF-16 or UTF-8 with a byte order mark, else UTF-8 when it is
/// valid, else the Western European code page (what an "ANSI" file most often is here).
pub fn decode(bytes: &[u8]) -> String {
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        let units: Vec<u16> = rest.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        return String::from_utf16_lossy(&units);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        let units: Vec<u16> = rest.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
        return String::from_utf16_lossy(&units);
    }
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_string(),
        Err(_) => bytes
            .iter()
            .map(|&b| if (0x80..0xA0).contains(&b) { crate::viewer::CP1252[(b - 0x80) as usize] } else { b as char })
            .collect(),
    }
}

/// One section: its name as written and its keys (lower case) with their values.
struct Section {
    name: String,
    keys: HashMap<String, String>,
    /// The keys in the file's order, for sections that are lists (shortcuts, history).
    order: Vec<String>,
}

impl Section {
    fn get(&self, key: &str) -> &str {
        self.keys.get(&key.to_ascii_lowercase()).map(String::as_str).unwrap_or("")
    }
    fn has(&self, key: &str) -> bool {
        self.keys.contains_key(&key.to_ascii_lowercase())
    }
    /// The numbers N for which `<prefix>N` is a key, in rising order.
    fn numbers(&self, prefix: &str) -> Vec<u32> {
        let mut out: Vec<u32> = self.keys.keys().filter_map(|k| k.strip_prefix(prefix)?.parse().ok()).collect();
        out.sort_unstable();
        out.dedup();
        out
    }
}

/// The sections of an INI text. A section that comes twice is one section; of a key that comes
/// twice the first one counts (as Windows reads it). `;` starts a comment line.
fn sections(text: &str) -> Vec<Section> {
    let mut out: Vec<Section> = Vec::new();
    let mut at: Option<usize> = None;
    for line in text.lines() {
        let line = line.trim_matches(|c: char| c == '\u{feff}' || c.is_whitespace());
        if line.is_empty() || line.starts_with(';') {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            let name = name.trim();
            at = Some(match out.iter().position(|s| s.name.eq_ignore_ascii_case(name)) {
                Some(i) => i,
                None => {
                    out.push(Section { name: name.to_string(), keys: HashMap::new(), order: Vec::new() });
                    out.len() - 1
                }
            });
            continue;
        }
        let (Some(i), Some((key, value))) = (at, line.split_once('=')) else { continue };
        let key = key.trim().to_ascii_lowercase();
        if key.is_empty() || out[i].keys.contains_key(&key) {
            continue;
        }
        out[i].order.push(key.clone());
        out[i].keys.insert(key, value.trim().to_string());
    }
    out
}

fn find<'a>(all: &'a [Section], name: &str) -> Option<&'a Section> {
    all.iter().find(|s| s.name.eq_ignore_ascii_case(name))
}

/// A menu section (`menuN`, `cmdN`, `paramN`, `pathN`): `-` is a separator, `-Name` opens a
/// submenu and `--` closes it.
fn menu(section: &Section, cut: &mut usize) -> Vec<MenuItem> {
    let mut out = Vec::new();
    let mut depth: u8 = 0;
    for n in section.numbers("menu") {
        let title = section.get(&format!("menu{n}"));
        if title == "--" {
            depth = depth.saturating_sub(1);
            continue;
        }
        if out.len() >= MAX_ENTRIES {
            *cut += 1;
            continue;
        }
        if title == "-" {
            out.push(MenuItem { depth, sep: true, ..Default::default() });
        } else if let Some(name) = title.strip_prefix('-') {
            out.push(MenuItem { title: name.to_string(), depth, submenu: true, ..Default::default() });
            depth = depth.saturating_add(1).min(32);
        } else {
            out.push(MenuItem {
                title: title.to_string(),
                depth,
                command: section.get(&format!("cmd{n}")).to_string(),
                params: section.get(&format!("param{n}")).to_string(),
                dir: section.get(&format!("path{n}")).to_string(),
                ..Default::default()
            });
        }
    }
    out
}

/// A button bar's buttons (`buttonN`, `cmdN`, `paramN`, `pathN`, `menuN`): a button without a
/// command is a separator.
fn bar(section: &Section, cut: &mut usize) -> Vec<BarButton> {
    let count: u32 = section.get("Buttoncount").parse().unwrap_or(0);
    let mut numbers = section.numbers("button");
    for n in section.numbers("cmd") {
        if !numbers.contains(&n) {
            numbers.push(n);
        }
    }
    numbers.sort_unstable();
    let mut out = Vec::new();
    for n in numbers {
        if count > 0 && n > count {
            continue; // left over from a longer bar
        }
        if out.len() >= MAX_ENTRIES {
            *cut += 1;
            continue;
        }
        let command = section.get(&format!("cmd{n}")).to_string();
        out.push(BarButton {
            sep: command.is_empty(),
            params: section.get(&format!("param{n}")).to_string(),
            dir: section.get(&format!("path{n}")).to_string(),
            tip: section.get(&format!("menu{n}")).to_string(),
            command,
        });
    }
    out
}

/// What an INI text of Total Commander holds. `size` is only passed through.
pub fn parse(text: &str, size: u64) -> Found {
    let all = sections(text);
    let mut found = Found { kind: "unknown".into(), size, sections: all.len(), ..Default::default() };
    let mut cut = 0;

    for s in &all {
        if s.has("RedirectSection") {
            found.elsewhere.push(Elsewhere { section: s.name.clone(), file: s.get("RedirectSection").to_string() });
        }
    }
    if let Some(s) = find(&all, "DirMenu") {
        found.hotlist = menu(s, &mut cut);
    }
    if let Some(s) = find(&all, "user") {
        found.start_menu = menu(s, &mut cut);
    }
    if let Some(s) = find(&all, "Buttonbar") {
        // In a bar file the section holds the buttons; in a settings file, the bar's file name.
        if s.has("Buttoncount") || s.has("button1") || s.has("cmd1") {
            found.bar = bar(s, &mut cut);
        }
        found.bar_file = s.get("Buttonbar").to_string();
    }
    for name in ["Shortcuts", "ShortcutsWin"] {
        let Some(s) = find(&all, name) else { continue };
        for key in &s.order {
            if key == "redirectsection" {
                continue;
            }
            if found.shortcuts.len() >= MAX_ENTRIES {
                cut += 1;
                continue;
            }
            let written = if name == "ShortcutsWin" { format!("W+{key}") } else { key.clone() };
            found.shortcuts.push(Shortcut { key: written.to_ascii_uppercase(), command: s.keys[key].clone() });
        }
    }
    if let Some(s) = find(&all, "Command line history") {
        for n in s.numbers("") {
            let line = s.get(&n.to_string());
            if !line.is_empty() && found.command_lines.len() < 200 {
                found.command_lines.push(line.to_string());
            }
        }
    }
    if let Some(s) = find(&all, "Configuration") {
        found.show_hidden = match s.get("ShowHiddenSystem") {
            "" => None,
            v => Some(v != "0"),
        };
    }

    let settings = ["Configuration", "DirMenu", "user", "Shortcuts", "left", "right", "Command line history", "Layout", "Colors"];
    found.kind = if !found.bar.is_empty() && !settings.iter().any(|n| *n != "Buttonbar" && find(&all, n).is_some()) {
        "bar"
    } else if settings.iter().any(|n| find(&all, n).is_some()) || !found.bar_file.is_empty() {
        "settings"
    } else if !found.bar.is_empty() {
        "bar"
    } else {
        "unknown"
    }
    .into();
    found.cut = cut;
    found
}

/// Reads the file at `path` (at most `MAX_BYTES`) and says what it holds.
pub fn read(path: &Path) -> Result<Found, String> {
    let name = || path.display().to_string();
    let meta = std::fs::metadata(path).map_err(|e| format!("Couldn't open {}: {e}", name()))?;
    if meta.is_dir() {
        return Err(format!("{} is a folder. Pick the settings file itself (usually wincmd.ini).", name()));
    }
    if meta.len() > MAX_BYTES {
        return Err(format!("{} is larger than {} MB: that is not a Total Commander settings file.", name(), MAX_BYTES / 1024 / 1024));
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    File::open(path)
        .and_then(|f| f.take(MAX_BYTES).read_to_end(&mut bytes))
        .map_err(|e| format!("Couldn't read {}: {e}", name()))?;
    Ok(parse(&decode(&bytes), bytes.len() as u64))
}

#[cfg(test)]
mod tests {
    use super::*;

    // Written for these tests; no real settings file was looked at.
    const SETTINGS: &str = "\
; a comment
[Configuration]
ShowHiddenSystem=1
UseRightButton=1

[Buttonbar]
Buttonbar=%COMMANDER_PATH%\\MY.BAR
Buttonheight=29

[DirMenu]
menu1=&Projects
cmd1=cd c:\\Projects\\
menu2=-&Work
menu3=Re&ports
cmd3=cd \"d:\\Work\\Reports 2026\"
path3=e:\\Backup\\Reports
menu4=-
menu5=-Deeper
menu6=Old
cmd6=cd d:\\Work\\Old
menu7=--
menu8=--
menu9=Not a folder
cmd9=cm_OpenDesktop
menu10=Home
cmd10=cd %USERPROFILE%

[user]
menu1=&Notepad
cmd1=notepad.exe
param1=%P%N
path1=c:\\Temp
menu2=-Tools
menu3=Calculator
cmd3=\"C:\\Program Files\\Calc\\calc.exe\"
menu4=--
menu5=-
menu6=Search
cmd6=cm_SearchFor

[Shortcuts]
C+D=cm_DirectoryHotlist
CS+F5=cm_SrcThumbs
A+F3=cm_List
F2=cm_RenameOnly

[ShortcutsWin]
E=cm_ExecuteDOS

[Command line history]
0=dir /s
1=ping example.org
3=cd ..

[Colors]
RedirectSection=%COMMANDER_PATH%\\colors.ini
";

    const BAR: &str = "\
[Buttonbar]
Buttoncount=5
button1=wcmicons.dll,1
cmd1=cm_RereadSource
menu1=Reread
button2=
iconic2=0
button3=c:\\Tools\\edit.exe
cmd3=c:\\Tools\\edit.exe
param3=%P%N
path3=c:\\Tools
menu3=My editor
button4=wcmicons.dll,30
cmd4=cd d:\\Media
button5=wcmicons.dll,9
cmd5=cm_PackFiles
button6=left over
cmd6=cm_Exit
";

    #[test]
    fn a_settings_file() {
        let found = parse(SETTINGS, 1234);
        assert_eq!(found.kind, "settings");
        assert_eq!(found.size, 1234);
        assert_eq!(found.sections, 8);
        assert_eq!(found.show_hidden, Some(true));
        assert_eq!(found.bar_file, "%COMMANDER_PATH%\\MY.BAR");
        assert!(found.bar.is_empty(), "the bar's buttons are in another file");
        assert_eq!(found.elsewhere, vec![Elsewhere { section: "Colors".into(), file: "%COMMANDER_PATH%\\colors.ini".into() }]);
        assert_eq!(found.cut, 0);
    }

    #[test]
    fn the_hotlist_with_submenus() {
        let found = parse(SETTINGS, 0);
        let rows: Vec<(String, u8, String, bool, bool)> =
            found.hotlist.iter().map(|m| (m.title.clone(), m.depth, m.command.clone(), m.sep, m.submenu)).collect();
        assert_eq!(
            rows,
            vec![
                ("&Projects".into(), 0, "cd c:\\Projects\\".into(), false, false),
                ("&Work".into(), 0, String::new(), false, true),
                ("Re&ports".into(), 1, "cd \"d:\\Work\\Reports 2026\"".into(), false, false),
                (String::new(), 1, String::new(), true, false),
                ("Deeper".into(), 1, String::new(), false, true),
                ("Old".into(), 2, "cd d:\\Work\\Old".into(), false, false),
                ("Not a folder".into(), 0, "cm_OpenDesktop".into(), false, false),
                ("Home".into(), 0, "cd %USERPROFILE%".into(), false, false),
            ]
        );
        assert_eq!(found.hotlist[2].dir, "e:\\Backup\\Reports");
    }

    #[test]
    fn the_start_menu() {
        let found = parse(SETTINGS, 0);
        let m = &found.start_menu;
        assert_eq!(m.len(), 5);
        assert_eq!((m[0].title.as_str(), m[0].command.as_str(), m[0].params.as_str(), m[0].dir.as_str()), ("&Notepad", "notepad.exe", "%P%N", "c:\\Temp"));
        assert!(m[1].submenu && m[1].title == "Tools" && m[1].depth == 0);
        assert_eq!((m[2].depth, m[2].command.as_str()), (1, "\"C:\\Program Files\\Calc\\calc.exe\""));
        assert!(m[3].sep && m[3].depth == 0);
        assert_eq!(m[4].command, "cm_SearchFor");
    }

    #[test]
    fn shortcuts_and_command_lines() {
        let found = parse(SETTINGS, 0);
        let keys: Vec<(&str, &str)> = found.shortcuts.iter().map(|s| (s.key.as_str(), s.command.as_str())).collect();
        assert_eq!(
            keys,
            vec![("C+D", "cm_DirectoryHotlist"), ("CS+F5", "cm_SrcThumbs"), ("A+F3", "cm_List"), ("F2", "cm_RenameOnly"), ("W+E", "cm_ExecuteDOS")]
        );
        assert_eq!(found.command_lines, vec!["dir /s", "ping example.org", "cd .."]);
    }

    #[test]
    fn a_button_bar_file() {
        let found = parse(BAR, 0);
        assert_eq!(found.kind, "bar");
        let b = &found.bar;
        assert_eq!(b.len(), 5, "button 6 is past Buttoncount");
        assert_eq!((b[0].command.as_str(), b[0].tip.as_str(), b[0].sep), ("cm_RereadSource", "Reread", false));
        assert!(b[1].sep);
        assert_eq!((b[2].command.as_str(), b[2].params.as_str(), b[2].dir.as_str(), b[2].tip.as_str()), ("c:\\Tools\\edit.exe", "%P%N", "c:\\Tools", "My editor"));
        assert_eq!(b[3].command, "cd d:\\Media");
        assert_eq!(b[4].command, "cm_PackFiles");
        assert!(found.hotlist.is_empty() && found.start_menu.is_empty() && found.shortcuts.is_empty());
    }

    #[test]
    fn other_files_and_odd_input() {
        assert_eq!(parse("", 0).kind, "unknown");
        assert_eq!(parse("just some text\nwith = signs\n", 0).kind, "unknown");
        assert_eq!(parse("[Other]\na=b\n", 0).kind, "unknown");
        // Section and key names in any case; a key twice: the first counts; a section twice: one.
        let found = parse("[CONFIGURATION]\nshowhiddensystem=0\nShowHiddenSystem=1\n[dirmenu]\nMENU1=A\nCMD1=cd c:\\a\n[DirMenu]\nmenu2=B\ncmd2=cd c:\\b\n", 0);
        assert_eq!(found.kind, "settings");
        assert_eq!(found.show_hidden, Some(false));
        assert_eq!(found.hotlist.len(), 2);
        assert_eq!(found.sections, 2);
        // More closes than opens, numbers with gaps, a value with "=" in it.
        let found = parse("[user]\nmenu1=--\nmenu5=X\ncmd5=a.exe /k=v\nmenu9=--\nmenu12=Y\n", 0);
        assert_eq!(found.start_menu.len(), 2);
        assert_eq!(found.start_menu[0].command, "a.exe /k=v");
        assert_eq!(found.start_menu[1].depth, 0);
        // Far too many entries: the rest is counted, not kept.
        let many: String = (1..=MAX_ENTRIES + 7).map(|n| format!("menu{n}=T{n}\ncmd{n}=cd c:\\{n}\n")).collect();
        let found = parse(&format!("[DirMenu]\n{many}"), 0);
        assert_eq!(found.hotlist.len(), MAX_ENTRIES);
        assert_eq!(found.cut, 7);
    }

    #[test]
    fn text_in_the_encodings_such_a_file_can_have() {
        let text = "[DirMenu]\nmenu1=Fotos Málaga\ncmd1=cd c:\\Fotos\\Málaga\n";
        let expect = "cd c:\\Fotos\\Málaga";
        // UTF-8 with and without a byte order mark.
        assert_eq!(parse(&decode(text.as_bytes()), 0).hotlist[0].command, expect);
        let mut bom = vec![0xEF, 0xBB, 0xBF];
        bom.extend_from_slice(text.as_bytes());
        assert_eq!(parse(&decode(&bom), 0).hotlist[0].command, expect);
        // UTF-16, little and big endian.
        let mut le = vec![0xFF, 0xFE];
        le.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
        assert_eq!(parse(&decode(&le), 0).hotlist[0].command, expect);
        let mut be = vec![0xFE, 0xFF];
        be.extend(text.encode_utf16().flat_map(u16::to_be_bytes));
        assert_eq!(parse(&decode(&be), 0).hotlist[0].command, expect);
        // The Western European code page ("ANSI"): á is one byte, 0xE1; € is 0x80.
        let ansi: Vec<u8> = text.chars().map(|c| if c == 'á' { 0xE1 } else { c as u8 }).collect();
        assert_eq!(parse(&decode(&ansi), 0).hotlist[0].command, expect);
        assert_eq!(decode(&[b'5', b' ', 0x80]), "5 €");
    }

    #[test]
    fn reading_a_file_only_reads() {
        let dir = std::env::temp_dir().join(format!("catamaran-tcimport-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("fixture.ini");
        std::fs::write(&file, SETTINGS).unwrap();
        let before = std::fs::metadata(&file).unwrap();

        let found = read(&file).unwrap();
        assert_eq!(found.kind, "settings");
        assert_eq!(found.size, SETTINGS.len() as u64);
        assert_eq!(found.hotlist.len(), 8);

        // The file is as it was, and nothing was put beside it.
        assert_eq!(std::fs::read_to_string(&file).unwrap(), SETTINGS);
        assert_eq!(std::fs::metadata(&file).unwrap().modified().unwrap(), before.modified().unwrap());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);

        assert!(read(&dir).unwrap_err().contains("is a folder"));
        assert!(read(&dir.join("missing.ini")).unwrap_err().starts_with("Couldn't open"));
        let big = dir.join("big.ini");
        let f = File::create(&big).unwrap();
        f.set_len(MAX_BYTES + 1).unwrap();
        drop(f);
        assert!(read(&big).unwrap_err().contains("larger than 8 MB"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
