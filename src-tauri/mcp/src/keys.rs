//! Key combination names, in the form the window's shortcut editor writes them (`comboOf` in
//! src/main.js): modifiers in the order Ctrl, Alt, Shift, Meta, then the key: `Ctrl+Shift+A`,
//! `Alt+F7`, `Ctrl+ArrowDown`, `Space`, `NumpadAdd`. `normalize` also takes the forms people and
//! models type (`ctrl+shift+a`, `Control+Up`, `Win+E`, `Ctrl+PgDn`) and gives the canonical one.

const NAMED: &[&str] = &[
    "Enter", "Escape", "Tab", "Space", "Backspace", "Delete", "Insert", "Home", "End", "PageUp", "PageDown",
    "ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight", "NumpadAdd", "NumpadSubtract", "NumpadMultiply",
    "NumpadDivide", "ContextMenu", "Pause", "PrintScreen",
];

const ALIASES: &[(&str, &str)] = &[
    ("esc", "Escape"), ("return", "Enter"), ("del", "Delete"), ("ins", "Insert"), ("pgup", "PageUp"),
    ("pgdn", "PageDown"), ("pgdown", "PageDown"), ("up", "ArrowUp"), ("down", "ArrowDown"), ("left", "ArrowLeft"),
    ("right", "ArrowRight"), ("bksp", "Backspace"), ("menu", "ContextMenu"), ("apps", "ContextMenu"),
    ("num+", "NumpadAdd"), ("num-", "NumpadSubtract"), ("num*", "NumpadMultiply"), ("num/", "NumpadDivide"),
    ("plus", "+"), ("minus", "-"),
];

/// The canonical name of a key combination, or why it isn't one.
pub fn normalize(text: &str) -> Result<String, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("empty key".into());
    }
    // "Ctrl++" is Ctrl with the + key.
    let (mods_part, key_part) = match text.strip_suffix("++") {
        Some(rest) => (rest, "+"),
        None if text == "+" => ("", "+"),
        None => match text.rfind('+') {
            Some(i) => (&text[..i], &text[i + 1..]),
            None => ("", text),
        },
    };
    let (mut ctrl, mut alt, mut shift, mut meta) = (false, false, false, false);
    for m in mods_part.split('+').map(str::trim).filter(|m| !m.is_empty()) {
        match m.to_ascii_lowercase().as_str() {
            "ctrl" | "control" | "ctl" => ctrl = true,
            "alt" | "option" => alt = true,
            "shift" => shift = true,
            "meta" | "win" | "windows" | "cmd" | "super" => meta = true,
            other => return Err(format!("unknown modifier \"{other}\" (use Ctrl, Alt, Shift or Meta)")),
        }
    }
    let key = key_name(key_part.trim()).ok_or_else(|| format!("unknown key \"{}\"", key_part.trim()))?;
    let mut out = String::new();
    for (on, name) in [(ctrl, "Ctrl+"), (alt, "Alt+"), (shift, "Shift+"), (meta, "Meta+")] {
        if on {
            out.push_str(name);
        }
    }
    out.push_str(&key);
    Ok(out)
}

fn key_name(key: &str) -> Option<String> {
    if key.is_empty() {
        return None;
    }
    let lower = key.to_ascii_lowercase();
    if let Some((_, canonical)) = ALIASES.iter().find(|(alias, _)| *alias == lower) {
        return Some((*canonical).to_string());
    }
    if let Some(named) = NAMED.iter().find(|n| n.eq_ignore_ascii_case(key)) {
        return Some((*named).to_string());
    }
    if let Some(n) = lower.strip_prefix('f').and_then(|n| n.parse::<u8>().ok()) {
        if (1..=24).contains(&n) && lower.len() <= 3 {
            return Some(format!("F{n}"));
        }
    }
    let mut chars = key.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) if !c.is_control() && !c.is_whitespace() => Some(c.to_uppercase().collect()),
        _ => None,
    }
}

/// The key combinations named in a line of the F1 key list (`"Up / Down, PgUp / PgDn"`,
/// `"Ctrl+F1"`), as far as they can be read; free text like "letters" is skipped.
pub fn keys_in_help(text: &str) -> Vec<String> {
    text.split([',', '/'])
        .filter_map(|part| {
            let part = part.trim();
            // "Ctrl+Alt+letter" and such describe a group, not one key.
            if part.split_whitespace().count() != 1 {
                return None;
            }
            normalize(part).ok()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_names_match_the_window() {
        assert_eq!(normalize("ctrl+shift+a").unwrap(), "Ctrl+Shift+A");
        assert_eq!(normalize("Shift+Ctrl+a").unwrap(), "Ctrl+Shift+A");
        assert_eq!(normalize("Control+Up").unwrap(), "Ctrl+ArrowUp");
        assert_eq!(normalize("alt+f7").unwrap(), "Alt+F7");
        assert_eq!(normalize("Win+E").unwrap(), "Meta+E");
        assert_eq!(normalize("Ctrl+PgDn").unwrap(), "Ctrl+PageDown");
        assert_eq!(normalize("space").unwrap(), "Space");
        assert_eq!(normalize("Ctrl++").unwrap(), "Ctrl++");
        assert_eq!(normalize("Ctrl+\\").unwrap(), "Ctrl+\\");
        assert_eq!(normalize("Ctrl+Shift+F12").unwrap(), "Ctrl+Shift+F12");
    }

    #[test]
    fn nonsense_is_refused() {
        assert!(normalize("").is_err());
        assert!(normalize("Hyper+A").is_err());
        assert!(normalize("Ctrl+Banana").is_err());
        assert!(normalize("F25").is_err());
    }

    #[test]
    fn help_lines_give_their_keys() {
        assert_eq!(keys_in_help("Up / Down, PgUp / PgDn"), ["ArrowUp", "ArrowDown", "PageUp", "PageDown"]);
        assert_eq!(keys_in_help("Ctrl+F1"), ["Ctrl+F1"]);
        assert!(keys_in_help("Ctrl+Alt+letters (quick search)").is_empty());
    }
}
