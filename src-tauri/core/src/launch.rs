//! The Start menu's own entries: a command line with placeholders for what the panels show.
//!
//! `%P` the active panel's folder, `%N` the name under its cursor, `%T` the other panel's folder,
//! `%M` the name under its cursor, `%S` all marked names (one argument each, only on its own),
//! `%%` a percent sign, `%NAME%` an environment variable. The line is split at spaces first, so
//! names with spaces need no quotes.

use crate::packers::split_command;
use serde::Deserialize;

/// What the panels show when the entry is chosen.
#[derive(Deserialize, Debug, Default, Clone)]
#[serde(rename_all = "camelCase", default)]
pub struct Shown {
    pub folder: String,
    pub name: String,
    pub target: String,
    pub target_name: String,
    pub marked: Vec<String>,
}

fn fill(part: &str, shown: &Shown) -> String {
    let mut out = String::new();
    let mut rest = part;
    while let Some(at) = rest.find('%') {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        // %NAME% wins over %N followed by letters.
        if let Some((name, value)) = after.find('%').filter(|&n| n > 0).and_then(|n| std::env::var(&after[..n]).ok().map(|v| (&after[..n], v))) {
            out.push_str(&value);
            rest = &after[name.len() + 1..];
            continue;
        }
        let known = match after.chars().next().map(|c| c.to_ascii_uppercase()) {
            Some('%') => Some("%"),
            Some('P') => Some(shown.folder.as_str()),
            Some('N') => Some(shown.name.as_str()),
            Some('T') => Some(shown.target.as_str()),
            Some('M') => Some(shown.target_name.as_str()),
            _ => None,
        };
        out.push_str(known.unwrap_or("%"));
        rest = if known.is_some() { &after[1..] } else { after };
    }
    out.push_str(rest);
    out
}

/// The program and its arguments. Arguments left empty by a placeholder are dropped.
pub fn program(line: &str, shown: &Shown) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for part in split_command(line) {
        if part.eq_ignore_ascii_case("%S") {
            out.extend(shown.marked.iter().cloned());
            continue;
        }
        let full = fill(&part, shown);
        if !full.is_empty() || out.is_empty() {
            out.push(full);
        }
    }
    match out.first() {
        Some(first) if !first.is_empty() => Ok(out),
        _ => Err("This entry has no program".into()),
    }
}

/// The folder an entry starts in: its own, else the active panel's.
pub fn start_folder(dir: &str, shown: &Shown) -> String {
    let dir = fill(dir.trim().trim_matches('"'), shown);
    if dir.is_empty() { shown.folder.clone() } else { dir }
}

/// Arguments as one string that a Windows program splits back into the same arguments.
pub fn quote(args: &[String]) -> String {
    let one = |arg: &String| {
        if !arg.is_empty() && !arg.contains([' ', '\t', '"']) {
            return arg.clone();
        }
        let mut out = String::from('"');
        let mut slashes = 0;
        for c in arg.chars() {
            match c {
                '\\' => slashes += 1,
                '"' => {
                    out.extend(std::iter::repeat_n('\\', slashes * 2 + 1));
                    slashes = 0;
                }
                _ => {
                    out.extend(std::iter::repeat_n('\\', slashes));
                    slashes = 0;
                }
            }
            if c != '\\' {
                out.push(c);
            }
        }
        out.extend(std::iter::repeat_n('\\', slashes * 2));
        out.push('"');
        out
    };
    args.iter().map(one).collect::<Vec<_>>().join(" ")
}

/// macOS and Linux: the programs to try, in order, for "open a terminal in `dir`" (Windows
/// starts its own command prompt). `os` is `std::env::consts::OS`. Each entry is a program
/// with its arguments; the caller also starts it with `dir` as its working folder, which is
/// all the last, plain ones go by.
pub fn terminal_candidates(os: &str, dir: &str) -> Vec<Vec<String>> {
    let line = |parts: &[&str]| parts.iter().map(|p| p.to_string()).collect::<Vec<String>>();
    if os == "macos" {
        return vec![line(&["open", "-a", "Terminal", dir])];
    }
    let mut list = Vec::new();
    // What the user set, as many Linux desktops honour it.
    if let Some(own) = std::env::var("TERMINAL").ok().filter(|t| !t.trim().is_empty()) {
        list.push(line(&[own.trim()]));
    }
    let flag = format!("--working-directory={dir}");
    list.extend([
        line(&["x-terminal-emulator"]),
        line(&["gnome-terminal", &flag]),
        line(&["konsole", "--workdir", dir]),
        line(&["xfce4-terminal", &flag]),
        line(&["alacritty", "--working-directory", dir]),
        line(&["kitty", "--directory", dir]),
        line(&["xterm"]),
    ]);
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminals_to_try_on_macos_and_linux() {
        assert_eq!(terminal_candidates("macos", "/Users/me/x y"), [["open", "-a", "Terminal", "/Users/me/x y"]]);
        let linux = terminal_candidates("linux", "/home/me/x y");
        let names: Vec<&str> = linux.iter().map(|l| l[0].as_str()).filter(|n| *n != std::env::var("TERMINAL").unwrap_or_default().trim()).collect();
        assert_eq!(names, ["x-terminal-emulator", "gnome-terminal", "konsole", "xfce4-terminal", "alacritty", "kitty", "xterm"]);
        let gnome = linux.iter().find(|l| l[0] == "gnome-terminal").unwrap();
        assert_eq!(gnome[1], "--working-directory=/home/me/x y", "one argument, spaces and all");
        assert!(linux.iter().all(|l| !l.is_empty() && !l[0].is_empty()));
    }

    fn shown() -> Shown {
        Shown {
            folder: "C:\\My Files".into(),
            name: "a b.txt".into(),
            target: "D:\\".into(),
            target_name: String::new(),
            marked: vec!["a b.txt".into(), "c.txt".into()],
        }
    }

    #[test]
    fn placeholders_become_whole_arguments() {
        let args = |line: &str| program(line, &shown()).unwrap();
        assert_eq!(args("edit.exe %P\\%N /x"), ["edit.exe", "C:\\My Files\\a b.txt", "/x"]);
        assert_eq!(args("\"C:\\Program Files\\t.exe\" %S %t"), ["C:\\Program Files\\t.exe", "a b.txt", "c.txt", "D:\\"]);
        assert_eq!(args("t.exe %M 100%% 5%"), ["t.exe", "100%", "5%"]); // nothing under the other cursor
        assert!(program("  ", &shown()).is_err());
        assert!(program("%M", &shown()).is_err());
    }

    #[test]
    fn environment_variables_win_over_letters() {
        // SAFETY of the test: a name nobody else reads.
        std::env::set_var("PCATAMARAN_TEST", "C:\\Env");
        assert_eq!(program("%PCATAMARAN_TEST%\\x.exe %NOSUCH_VAR_HERE%", &shown()).unwrap()[0], "C:\\Env\\x.exe");
        assert_eq!(start_folder("%PCATAMARAN_TEST%", &shown()), "C:\\Env");
        assert_eq!(start_folder("", &shown()), "C:\\My Files");
    }

    #[test]
    fn quoting_survives_windows_splitting() {
        let q = |a: &str| quote(&[a.to_string()]);
        assert_eq!(q("plain"), "plain");
        assert_eq!(q("a b\\"), "\"a b\\\\\"");
        assert_eq!(q("say \"hi\""), "\"say \\\"hi\\\"\"");
        assert_eq!(quote(&["a".into(), "".into()]), "a \"\"");
    }
}
