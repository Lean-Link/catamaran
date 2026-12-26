//! Options > Display > Short (8.3) names: the names Windows keeps for old programs. Asked for
//! only when the option is on, after a folder is shown.

use std::collections::HashMap;
use std::path::Path;

/// Full name -> 8.3 name of the entries of `dir` that have a separate one (names that fit 8.3
/// have none, and many drives make none at all).
#[cfg(windows)]
pub fn short_names(dir: &Path) -> std::io::Result<HashMap<String, String>> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{GetLastError, ERROR_FILE_NOT_FOUND, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        FindClose, FindExInfoStandard, FindExSearchNameMatch, FindFirstFileExW, FindNextFileW, FIND_FIRST_EX_LARGE_FETCH, WIN32_FIND_DATAW,
    };
    let text = |w: &[u16]| String::from_utf16_lossy(&w[..w.iter().position(|&c| c == 0).unwrap_or(w.len())]);
    let pattern: Vec<u16> = dir.join("*").as_os_str().encode_wide().chain(Some(0)).collect();
    let mut out = HashMap::new();
    // SAFETY: `pattern` ends in a zero, `data` is written by the calls, the handle is closed below.
    unsafe {
        let mut data: WIN32_FIND_DATAW = std::mem::zeroed();
        let find = FindFirstFileExW(
            pattern.as_ptr(),
            FindExInfoStandard,
            (&mut data as *mut WIN32_FIND_DATAW).cast(),
            FindExSearchNameMatch,
            std::ptr::null(),
            FIND_FIRST_EX_LARGE_FETCH,
        );
        if find == INVALID_HANDLE_VALUE {
            let code = GetLastError();
            return if code == ERROR_FILE_NOT_FOUND { Ok(out) } else { Err(std::io::Error::from_raw_os_error(code as i32)) };
        }
        loop {
            if data.cAlternateFileName[0] != 0 {
                out.insert(text(&data.cFileName), text(&data.cAlternateFileName));
            }
            if FindNextFileW(find, &mut data) == 0 {
                break;
            }
        }
        FindClose(find);
    }
    Ok(out)
}

#[cfg(not(windows))]
pub fn short_names(_dir: &Path) -> std::io::Result<HashMap<String, String>> {
    Ok(HashMap::new())
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn short_names_are_names_of_the_same_files() {
        // Program Files has a short name on every Windows that makes them for its system drive.
        let root = std::env::var("SystemDrive").unwrap_or("C:".into()) + "\\";
        let names = short_names(Path::new(&root)).unwrap();
        for (long, short) in names.iter().take(3) {
            assert!(short.len() <= 12, "{short}");
            assert_eq!(Path::new(&root).join(short).exists(), Path::new(&root).join(long).exists(), "{long} {short}");
        }
        assert!(short_names(Path::new("C:\\no such folder 123")).is_err());
    }
}
