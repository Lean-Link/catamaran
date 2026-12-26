//! Options > Language: files with the program's texts in another language (src/i18n.js), kept in
//! the folder `languages` beside settings.toml.

use crate::file_ops;
use serde::Serialize;
use std::path::{Path, PathBuf};
use tauri::AppHandle;

/// All texts in a wordy language are well below this.
const MAX: u64 = 4 << 20;

#[derive(Serialize, Debug, PartialEq)]
pub struct LanguageFile {
    path: String,
    language: String,
}

fn folder(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(crate::settings::config_dir(app)?.join("languages"))
}

fn read(path: &Path) -> Result<String, String> {
    let say = |e: std::io::Error| format!("{}: {}", path.display(), file_ops::describe(&e));
    if std::fs::metadata(path).map_err(say)?.len() > MAX {
        return Err(format!("{} is too big for a language file", path.display()));
    }
    std::fs::read_to_string(path).map_err(say)
}

fn files_in(dir: &Path) -> Vec<LanguageFile> {
    let mut list: Vec<LanguageFile> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("json")))
        .map(|p| {
            let named = read(&p).ok().and_then(|t| serde_json::from_str::<serde_json::Value>(t.trim_start_matches('\u{feff}')).ok()).and_then(|v| v["language"].as_str().map(str::to_string));
            LanguageFile { language: named.filter(|n| !n.is_empty()).unwrap_or_else(|| p.file_stem().unwrap_or_default().to_string_lossy().into_owned()), path: p.display().to_string() }
        })
        .collect();
    list.sort_by_key(|f| f.language.to_lowercase());
    list
}

/// Writes a new file `<name>.json` in `dir`; never over another one.
fn create_in(dir: &Path, name: &str, text: &str) -> Result<String, String> {
    file_ops::check_part(name)?;
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {}", dir.display(), file_ops::describe(&e)))?;
    let mut path = dir.join(format!("{name}.json"));
    if path.exists() {
        path = file_ops::free_name(&path);
    }
    std::fs::write(&path, text).map_err(|e| format!("{}: {}", path.display(), file_ops::describe(&e)))?;
    Ok(path.display().to_string())
}

#[tauri::command]
pub async fn language_files(app: AppHandle) -> Result<Vec<LanguageFile>, String> {
    Ok(files_in(&folder(&app)?))
}

#[tauri::command]
pub async fn language_read(path: String) -> Result<String, String> {
    read(Path::new(&path))
}

#[tauri::command]
pub async fn language_new(app: AppHandle, name: String, text: String) -> Result<String, String> {
    create_in(&folder(&app)?, &name, &text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_made_listed_and_never_replaced() {
        let dir = std::env::temp_dir().join(format!("catamaran-lang-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(files_in(&dir).is_empty());
        let a = create_in(&dir, "Test", "\u{feff}{\"language\":\"Zz\",\"texts\":{}}").unwrap();
        let b = create_in(&dir, "Test", "not json").unwrap();
        assert_ne!(a, b);
        let names: Vec<String> = files_in(&dir).into_iter().map(|f| f.language).collect();
        assert_eq!(names, ["Test (2)", "Zz"]);
        assert!(create_in(&dir, "..\\x", "").is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
