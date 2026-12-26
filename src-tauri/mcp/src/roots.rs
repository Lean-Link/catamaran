//! The folders the file tools may touch (docs/mcp-server-design.md, "Command-line options" and
//! "Paths"): `--root` folders, or else the client's MCP roots. Every path a file tool gets is
//! made absolute, cleared of `.` and `..`, resolved through links and junctions as far as it
//! exists, and must then lie inside one root.

use std::path::{Component, Path, PathBuf};
use std::sync::RwLock;

/// The current roots. Fixed when they came from `--root`; otherwise replaced whenever the client
/// reports its roots (at start and on `notifications/roots/list_changed`).
pub struct Roots {
    fixed: bool,
    list: RwLock<Vec<PathBuf>>,
}

impl Roots {
    /// From `--root` options: each must be an existing folder.
    pub fn fixed(dirs: &[String]) -> Result<Roots, String> {
        let mut list = Vec::new();
        for d in dirs {
            list.push(root_dir(Path::new(d)).map_err(|e| format!("--root {d}: {e}"))?);
        }
        Ok(Roots { fixed: !list.is_empty(), list: RwLock::new(list) })
    }

    /// True when `--root` was given, so the client's roots are not asked for.
    pub fn is_fixed(&self) -> bool {
        self.fixed
    }

    pub fn get(&self) -> Vec<PathBuf> {
        self.list.read().map(|l| l.clone()).unwrap_or_default()
    }

    pub fn is_empty(&self) -> bool {
        self.list.read().map(|l| l.is_empty()).unwrap_or(true)
    }

    /// Replaces the roots with the client's (`file://` URIs; others are ignored). Returns
    /// whether the list changed.
    pub fn set_from_uris<'a>(&self, uris: impl IntoIterator<Item = &'a str>) -> bool {
        if self.fixed {
            return false;
        }
        let mut list: Vec<PathBuf> = uris.into_iter().filter_map(path_from_uri).filter_map(|p| root_dir(&p).ok()).collect();
        list.dedup();
        match self.list.write() {
            Ok(mut current) if *current != list => {
                *current = list;
                true
            }
            _ => false,
        }
    }

    pub fn display(&self) -> Vec<String> {
        self.get().iter().map(|p| p.display().to_string()).collect()
    }

    /// Checks a path argument and returns it in the form handed to the engine (no `\\?\`
    /// prefix). The item itself is not resolved when it is a link, so deleting or renaming a
    /// link acts on the link; but what a link points to must lie inside a root too.
    pub fn check(&self, arg: &str) -> Result<PathBuf, String> {
        let roots = self.get();
        if roots.is_empty() {
            return Err("No folders are open to the file tools (start catamaran-mcp with --root, or let the client share its roots)".into());
        }
        let raw = Path::new(arg.trim());
        if arg.trim().is_empty() {
            return Err("Give a path".into());
        }
        if !raw.is_absolute() {
            return Err(format!("{arg}: give an absolute path (for example {})", roots[0].display()));
        }
        let plain = lexical(raw);
        let item = resolve(&plain);
        // Say where the path really leads when `..`, `/` or a link changed it.
        let leads = if text_of(&item).eq_ignore_ascii_case(&arg.trim().replace('/', std::path::MAIN_SEPARATOR_STR)) { String::new() } else { format!(" (that is {})", item.display()) };
        let outside = || format!("{arg}{leads}: outside the folders the file tools may use ({})", self.display().join("; "));
        if !roots.iter().any(|r| inside(&item, r)) {
            return Err(outside());
        }
        // A link inside a root that points elsewhere: refused, so nothing outside is read or changed.
        if let Ok(target) = std::fs::canonicalize(&item) {
            let target = simplify(&target);
            if !roots.iter().any(|r| inside(&target, r)) {
                return Err(format!("{arg}: points to {}, {}", target.display(), "outside the folders the file tools may use"));
            }
        }
        Ok(item)
    }

    /// True if `path` (already checked or a root itself) is one of the roots: such folders are
    /// never deleted, moved or renamed.
    pub fn is_root(&self, path: &Path) -> bool {
        self.get().iter().any(|r| same(path, r))
    }

    /// The root that holds `path`, for listing drives.
    pub fn any_on_drive(&self, drive_root: &str) -> bool {
        let drive = drive_root.trim_end_matches(['\\', '/']).to_lowercase();
        self.get().iter().any(|r| {
            let r = r.display().to_string().to_lowercase();
            r == drive || r.starts_with(&format!("{drive}\\")) || r.starts_with(&format!("{drive}/")) || drive == "/" && r.starts_with('/')
        })
    }
}

/// A root folder: absolute, existing, a folder, fully resolved.
fn root_dir(p: &Path) -> Result<PathBuf, String> {
    if !p.is_absolute() {
        return Err("not an absolute path".into());
    }
    let real = std::fs::canonicalize(p).map_err(|e| e.to_string())?;
    if !real.is_dir() {
        return Err("not a folder".into());
    }
    Ok(simplify(&real))
}

/// Removes `.` and `..` without touching the disk (`C:\a\..\b` → `C:\b`); `..` never climbs
/// above the drive or root.
pub fn lexical(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                if out.file_name().is_some() {
                    out.pop();
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Resolves links in the part of `p` that exists, keeping the last component as named (so a
/// link is the link, not its target). Names below the first missing folder are kept as given.
fn resolve(p: &Path) -> PathBuf {
    let Some(name) = p.file_name() else {
        return std::fs::canonicalize(p).map(|r| simplify(&r)).unwrap_or_else(|_| p.to_path_buf());
    };
    let parent = p.parent().unwrap_or(p);
    let mut existing = parent.to_path_buf();
    let mut rest: Vec<std::ffi::OsString> = Vec::new();
    loop {
        if let Ok(real) = std::fs::canonicalize(&existing) {
            let mut out = simplify(&real);
            for part in rest.iter().rev() {
                out.push(part);
            }
            out.push(name);
            return out;
        }
        match (existing.file_name().map(|n| n.to_os_string()), existing.parent()) {
            (Some(n), Some(up)) => {
                rest.push(n);
                existing = up.to_path_buf();
            }
            _ => return p.to_path_buf(),
        }
    }
}

/// `\\?\C:\x` → `C:\x`, `\\?\UNC\server\share\x` → `\\server\share\x`: canonicalize's verbatim
/// form, which the engine's messages and the Recycle Bin should not see.
pub fn simplify(p: &Path) -> PathBuf {
    let s = p.as_os_str().to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{rest}"));
    }
    if let Some(rest) = s.strip_prefix(r"\\?\") {
        if rest.len() >= 2 && rest.as_bytes()[1] == b':' {
            return PathBuf::from(rest);
        }
    }
    p.to_path_buf()
}

fn same_part(a: &std::ffi::OsStr, b: &std::ffi::OsStr) -> bool {
    if cfg!(windows) {
        a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
    } else {
        a == b
    }
}

fn text_of(p: &Path) -> String {
    p.display().to_string()
}

/// `path` is `root` or below it (whole components; case-insensitive on Windows).
pub fn inside(path: &Path, root: &Path) -> bool {
    let mut p = path.components();
    root.components().all(|rc| p.next().is_some_and(|pc| same_part(pc.as_os_str(), rc.as_os_str())))
}

fn same(a: &Path, b: &Path) -> bool {
    inside(a, b) && inside(b, a)
}

/// `file:///C:/Users/me%20x` → `C:\Users\me x`; `file://server/share` → `\\server\share`.
pub fn path_from_uri(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://").or_else(|| uri.strip_prefix("FILE://"))?;
    let decoded = percent_decode(rest)?;
    let (host, path) = match decoded.find('/') {
        Some(i) => (&decoded[..i], &decoded[i..]),
        None => (decoded.as_str(), "/"),
    };
    if cfg!(windows) {
        let path = path.trim_start_matches('/');
        if !host.is_empty() && !host.eq_ignore_ascii_case("localhost") {
            return Some(PathBuf::from(format!(r"\\{host}\{}", path.replace('/', "\\"))));
        }
        let bytes = path.as_bytes();
        if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
            let path = if path.len() == 2 { format!("{path}\\") } else { path.replace('/', "\\") };
            return Some(PathBuf::from(path));
        }
        None
    } else {
        (host.is_empty() || host == "localhost").then(|| PathBuf::from(path))
    }
}

fn percent_decode(s: &str) -> Option<String> {
    let mut out = Vec::with_capacity(s.len());
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = s.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dots_are_removed_without_climbing_above_the_root() {
        if cfg!(windows) {
            assert_eq!(lexical(Path::new(r"C:\a\.\b\..\c")), PathBuf::from(r"C:\a\c"));
            assert_eq!(lexical(Path::new(r"C:\..\..\x")), PathBuf::from(r"C:\x"));
        }
    }

    #[test]
    fn inside_compares_whole_components() {
        if cfg!(windows) {
            assert!(inside(Path::new(r"C:\Data\x"), Path::new(r"c:\data")));
            assert!(!inside(Path::new(r"C:\Database"), Path::new(r"C:\Data")));
            assert!(inside(Path::new(r"C:\Data"), Path::new(r"C:\Data")));
        }
    }

    #[test]
    fn file_uris_become_paths() {
        if cfg!(windows) {
            assert_eq!(path_from_uri("file:///C:/Users/me%20x"), Some(PathBuf::from(r"C:\Users\me x")));
            assert_eq!(path_from_uri("file://server/share/a"), Some(PathBuf::from(r"\\server\share\a")));
            assert_eq!(path_from_uri("https://example.com"), None);
        }
    }

    #[test]
    fn verbatim_prefixes_are_dropped() {
        assert_eq!(simplify(Path::new(r"\\?\C:\x")), PathBuf::from(r"C:\x"));
        assert_eq!(simplify(Path::new(r"\\?\UNC\srv\share")), PathBuf::from(r"\\srv\share"));
    }

    #[test]
    fn paths_outside_the_roots_are_refused() {
        let base = std::env::temp_dir().join(format!("catamaran-roots-{}", std::process::id()));
        let root = base.join("root");
        std::fs::create_dir_all(root.join("sub")).unwrap();
        std::fs::create_dir_all(base.join("other")).unwrap();
        let roots = Roots::fixed(&[root.display().to_string()]).unwrap();
        assert!(roots.check(&root.join("sub").display().to_string()).is_ok());
        assert!(roots.check(&root.join("new").join("deeper").display().to_string()).is_ok());
        assert!(roots.check(&root.join("..").join("other").display().to_string()).is_err());
        assert!(roots.check(&base.join("other").display().to_string()).is_err());
        assert!(roots.check("relative\\path").is_err());
        let _ = std::fs::remove_dir_all(base);
    }
}
