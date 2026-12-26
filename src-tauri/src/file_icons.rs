//! File-list icons from Windows (Options > Display > "Windows icons"): the icon Windows shows
//! for a file type, by extension, as the original does. The pixels go to the frontend, which
//! turns each into one CSS picture, so a folder of thousands of files asks once per type.
//! Files are never opened for this (SHGFI_USEFILEATTRIBUTES): a type's icon comes from the
//! registry, so a slow or offline drive costs nothing.
//! Programs, shortcuts and icon files (`OWN_ICON_EXTS`) show their own picture instead, as in
//! the original: `file_icons` asks Windows for those by path (shortcuts with the arrow overlay).
//! `overlay_icons` gives the marks that cloud, version control and share tools put on files.

use serde::Serialize;

/// One icon: `size` × `size` pixels, RGBA, rows top to bottom.
#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct IconPixels {
    pub key: String,
    pub size: u32,
    pub rgba: Vec<u8>,
}

/// The icons for `keys`: a lower-case extension (`txt`), `""` for files without one, or
/// `/dir` for folders. Types Windows has no icon for are left out (the built-in one stays).
/// `px`: the size wanted; the pictures are 16, 32 or 48 px at 100 % scaling.
#[tauri::command]
pub async fn file_type_icons(keys: Vec<String>, px: Option<u32>) -> Result<Vec<IconPixels>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let px = px.unwrap_or(16);
        Ok(keys.into_iter().take(500).filter_map(|key| imp::icon_for(&key, px).map(|(size, rgba)| IconPixels { key, size, rgba })).collect())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Extensions whose files each have their own icon (read from the file itself, by path).
pub const OWN_ICON_EXTS: &[&str] = &["exe", "lnk", "ico", "cur", "ani", "url", "scr", "cpl", "appref-ms"];

/// The icons of the files at `paths` (each file's own: a program's, a shortcut's target's with
/// the shortcut arrow, an .ico's picture), keyed by the path as given. Only absolute paths of
/// files with an extension in `OWN_ICON_EXTS`; others, and files Windows can't read an icon
/// from, are left out (the type icon stays).
#[tauri::command]
pub async fn file_icons(paths: Vec<String>, px: Option<u32>) -> Result<Vec<IconPixels>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let px = px.unwrap_or(16);
        Ok(paths
            .into_iter()
            .take(500)
            .filter(|p| own_icon_path(p))
            .filter_map(|key| imp::icon_of_file(&key, px).map(|(size, rgba)| IconPixels { key, size, rgba }))
            .collect())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// The marks of some files: `marks[i]` is the number of `paths[i]`'s mark, 0 for none.
#[derive(Serialize, Debug, Default)]
pub struct Overlays {
    pub marks: Vec<u8>,
    /// The pictures of the marks the caller doesn't have yet (`key` = the number), as large as an
    /// icon and see-through where the icon shows.
    pub pictures: Vec<IconPixels>,
}

/// Windows' overlay marks for the files at `paths` (absolute). This reads from the files' folder
/// and runs the overlay tools installed on the PC, so the window asks only for rows in sight.
#[tauri::command]
pub async fn overlay_icons(paths: Vec<String>, px: Option<u32>, known: Vec<u8>) -> Result<Overlays, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let ok = |p: &&String| std::path::Path::new(p.as_str()).is_absolute();
        let marks: Vec<u8> = paths.iter().take(200).map(|p| Some(p).filter(ok).map_or(0, |p| imp::overlay_of(p))).collect();
        let mut new: Vec<u8> = marks.iter().copied().filter(|m| *m != 0 && !known.contains(m)).collect();
        new.sort_unstable();
        new.dedup();
        let pictures = new
            .into_iter()
            .filter_map(|m| imp::overlay_picture(m, px.unwrap_or(16)).map(|(size, rgba)| IconPixels { key: m.to_string(), size, rgba }))
            .collect();
        Overlays { marks, pictures }
    })
    .await
    .map_err(|e| e.to_string())
}

/// An absolute path of a file whose type has per-file icons.
pub(crate) fn own_icon_path(path: &str) -> bool {
    let p = std::path::Path::new(path);
    p.is_absolute()
        && p.extension().and_then(|e| e.to_str()).is_some_and(|e| OWN_ICON_EXTS.iter().any(|x| x.eq_ignore_ascii_case(e)))
}

/// Only letters, digits and a few signs: an extension from a file name can't turn into a path.
pub(crate) fn safe_key(key: &str) -> bool {
    key == "/dir" || (key.len() <= 32 && key.chars().all(|c| c.is_alphanumeric() || "_-+~$#".contains(c)))
}

#[cfg(windows)]
mod imp {
    use windows::core::PCWSTR;
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetObjectW, BITMAP, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
        DIB_RGB_COLORS, HBITMAP, HGDIOBJ,
    };
    use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL};
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
    use windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES;
    use windows::Win32::UI::Controls::{IImageList, ILD_TRANSPARENT};
    use windows::Win32::UI::Shell::{
        SHGetFileInfoW, SHGetIconOverlayIndexW, SHGetImageList, IDO_SHGIOI_LINK, SHFILEINFOW, SHGFI_FLAGS, SHGFI_ICON,
        SHGFI_LARGEICON, SHGFI_LINKOVERLAY, SHGFI_OVERLAYINDEX, SHGFI_SMALLICON, SHGFI_SYSICONINDEX, SHGFI_USEFILEATTRIBUTES,
        SHIL_EXTRALARGE, SHIL_LARGE, SHIL_SMALL,
    };
    use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO};

    pub fn icon_for(key: &str, px: u32) -> Option<(u32, Vec<u8>)> {
        if !super::safe_key(key) {
            return None;
        }
        let (name, attrs) = if key == "/dir" {
            ("folder".to_string(), FILE_ATTRIBUTE_DIRECTORY)
        } else if key.is_empty() {
            ("file".to_string(), FILE_ATTRIBUTE_NORMAL)
        } else {
            (format!("file.{key}"), FILE_ATTRIBUTE_NORMAL)
        };
        shell_icon(&name, attrs, SHGFI_USEFILEATTRIBUTES, px)
    }

    /// A file's own icon, read from the file (shortcuts: their target's, with the arrow).
    pub fn icon_of_file(path: &str, px: u32) -> Option<(u32, Vec<u8>)> {
        let lower = path.to_ascii_lowercase();
        let overlay = if lower.ends_with(".lnk") || lower.ends_with(".url") { SHGFI_LINKOVERLAY } else { SHGFI_FLAGS(0) };
        shell_icon(path, FILE_ATTRIBUTE_NORMAL, overlay, px)
    }

    /// Only one icon request asks Windows at a time: when two overlap, SHGetFileInfoW can report
    /// success yet hand back no icon (seen for a program's own icon while a type icon was asked
    /// for on another thread).
    static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn shell_icon(name: &str, attrs: FILE_FLAGS_AND_ATTRIBUTES, extra: SHGFI_FLAGS, px: u32) -> Option<(u32, Vec<u8>)> {
        let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
        // Windows hands out 16 and 32 px icons directly; 48 px ones are in its image list.
        let big = px > 32;
        let flags = SHGFI_ICON | extra | if big { SHGFI_SYSICONINDEX } else if px > 16 { SHGFI_LARGEICON } else { SHGFI_SMALLICON };
        let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        unsafe {
            // Some shell extensions need COM on the asking thread.
            let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
            let mut result = None;
            // A second try covers the same empty answer from any other cause.
            for _ in 0..2 {
                let mut info = SHFILEINFOW::default();
                let ok = SHGetFileInfoW(PCWSTR(wide.as_ptr()), attrs, Some(&mut info), size_of::<SHFILEINFOW>() as u32, flags);
                if ok != 0 && !info.hIcon.is_invalid() {
                    if big {
                        // The overlay's number goes in bits 8–11 of the drawing style.
                        let arrow = if extra.contains(SHGFI_LINKOVERLAY) { link_mark() << 8 } else { 0 };
                        result = from_list(SHIL_EXTRALARGE as i32, info.iIcon, ILD_TRANSPARENT.0 | arrow);
                    }
                    result = result.or_else(|| pixels(info.hIcon));
                    let _ = DestroyIcon(info.hIcon);
                    break;
                }
            }
            if com {
                CoUninitialize();
            }
            result
        }
    }

    /// The mark Windows puts on shortcuts (our shortcut icons have it already).
    unsafe fn link_mark() -> u32 {
        SHGetIconOverlayIndexW(PCWSTR::null(), IDO_SHGIOI_LINK as i32).try_into().unwrap_or(0)
    }

    /// Picture `index` of one of Windows' own image lists.
    unsafe fn from_list(list: i32, index: i32, style: u32) -> Option<(u32, Vec<u8>)> {
        let images: IImageList = SHGetImageList(list).ok()?;
        let icon = images.GetIcon(index, style).ok()?;
        let found = pixels(icon);
        let _ = DestroyIcon(icon);
        found
    }

    /// Runs `work` with COM ready on this thread: overlay tools are COM objects.
    unsafe fn with_com<T>(work: impl FnOnce() -> T) -> T {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let result = work();
        if com {
            CoUninitialize();
        }
        result
    }

    /// The number of the mark on a file, 0 for none (and for the shortcut arrow).
    pub fn overlay_of(path: &str) -> u8 {
        let wide: Vec<u16> = path.encode_utf16().chain(Some(0)).collect();
        let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        unsafe {
            with_com(|| {
                let mut info = SHFILEINFOW::default();
                let flags = SHGFI_ICON | SHGFI_SMALLICON | SHGFI_OVERLAYINDEX;
                if SHGetFileInfoW(PCWSTR(wide.as_ptr()), FILE_ATTRIBUTE_NORMAL, Some(&mut info), size_of::<SHFILEINFOW>() as u32, flags) == 0 {
                    return 0;
                }
                if !info.hIcon.is_invalid() {
                    let _ = DestroyIcon(info.hIcon);
                }
                let mark = (info.iIcon as u32 >> 24) as u8;
                if u32::from(mark) == link_mark() { 0 } else { mark }
            })
        }
    }

    pub fn overlay_picture(mark: u8, px: u32) -> Option<(u32, Vec<u8>)> {
        let list = if px > 32 { SHIL_EXTRALARGE } else if px > 16 { SHIL_LARGE } else { SHIL_SMALL } as i32;
        let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        unsafe {
            with_com(|| {
                let images: IImageList = SHGetImageList(list).ok()?;
                let index = images.GetOverlayImage(mark.into()).ok()?;
                from_list(list, index, ILD_TRANSPARENT.0)
            })
        }
    }

    /// A bitmap's width, height and pixels as Windows keeps them: BGRA, rows top to bottom.
    pub unsafe fn bitmap_pixels(bitmap: HBITMAP) -> Option<(u32, u32, Vec<u8>)> {
        let mut bm = BITMAP::default();
        if GetObjectW(HGDIOBJ(bitmap.0), size_of::<BITMAP>() as i32, Some(&mut bm as *mut _ as *mut _)) == 0 {
            return None;
        }
        let (w, h) = (bm.bmWidth as u32, bm.bmHeight.unsigned_abs());
        let mut bmi = BITMAPINFO::default();
        bmi.bmiHeader = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w as i32,
            biHeight: -(h as i32), // top-down rows
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        };
        let mut buf = vec![0u8; (w * h * 4) as usize];
        let dc = CreateCompatibleDC(None);
        let lines = GetDIBits(dc, bitmap, 0, h, Some(buf.as_mut_ptr().cast()), &mut bmi, DIB_RGB_COLORS);
        let _ = DeleteDC(dc);
        (lines != 0).then_some((w, h, buf))
    }

    /// The icon's pixels as RGBA. Icons without an alpha channel take it from their mask.
    unsafe fn pixels(icon: HICON) -> Option<(u32, Vec<u8>)> {
        let mut ii = ICONINFO::default();
        GetIconInfo(icon, &mut ii).ok()?;
        let color = if ii.hbmColor.is_invalid() { None } else { bitmap_pixels(ii.hbmColor) };
        let mask = if ii.hbmMask.is_invalid() { None } else { bitmap_pixels(ii.hbmMask) };
        if !ii.hbmColor.is_invalid() {
            let _ = DeleteObject(HGDIOBJ(ii.hbmColor.0));
        }
        if !ii.hbmMask.is_invalid() {
            let _ = DeleteObject(HGDIOBJ(ii.hbmMask.0));
        }
        let (w, h, mut bgra) = color?;
        if w != h || w == 0 {
            return None;
        }
        let has_alpha = bgra.chunks_exact(4).any(|p| p[3] != 0);
        for (i, px) in bgra.chunks_exact_mut(4).enumerate() {
            px.swap(0, 2); // BGRA -> RGBA
            if !has_alpha {
                // Old-style icon: the mask says which pixels are transparent (white = see-through).
                let see_through = mask.as_ref().is_some_and(|(_, _, m)| m.get(i * 4).copied().unwrap_or(0) != 0);
                px[3] = if see_through { 0 } else { 255 };
            }
        }
        Some((w, bgra))
    }
}

#[cfg(windows)]
pub(crate) use imp::bitmap_pixels;

#[cfg(not(windows))]
mod imp {
    pub fn icon_for(_key: &str, _px: u32) -> Option<(u32, Vec<u8>)> {
        None
    }
    pub fn icon_of_file(_path: &str, _px: u32) -> Option<(u32, Vec<u8>)> {
        None
    }
    pub fn overlay_of(_path: &str) -> u8 {
        0
    }
    pub fn overlay_picture(_mark: u8, _px: u32) -> Option<(u32, Vec<u8>)> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_checked() {
        for good in ["txt", "", "/dir", "tar_gz", "c++"] {
            assert!(safe_key(good), "{good}");
        }
        for bad in ["..\\x", "a/b", "a.b", "x:y", &"a".repeat(40)] {
            assert!(!safe_key(bad), "{bad}");
        }
    }

    #[test]
    fn only_program_like_files_get_their_own_icon() {
        // Full paths on this system: a path with a drive letter is not one off Windows.
        let at = |name: &str| if cfg!(windows) { format!("C:\\x\\{name}") } else { format!("/x/{name}") };
        assert!(own_icon_path(&at("notepad.exe")));
        assert!(own_icon_path(&at("Link.LNK")));
        for no in ["notepad.exe".to_string(), at("a.txt"), at("noext"), at("a.exe.txt")] {
            assert!(!own_icon_path(&no), "{no}");
        }
    }

    /// A program's own icon differs from the generic program icon (notepad's notebook).
    #[cfg(windows)]
    #[test]
    fn a_program_shows_its_own_icon() {
        let windir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
        let notepad = format!("{windir}\\System32\\notepad.exe");
        let own = imp::icon_of_file(&notepad, 16).expect("notepad's icon");
        let generic = imp::icon_for("exe", 16).expect("the program type icon");
        assert_eq!(own.1.len(), (own.0 * own.0 * 4) as usize);
        assert_ne!(own.1, generic.1, "notepad.exe should not show the generic program icon");
    }

    #[cfg(windows)]
    #[test]
    fn larger_icons_are_larger_and_marks_have_pictures() {
        let side = |px| imp::icon_for("txt", px).map(|(size, _)| size).expect("an icon");
        let (small, large, extra) = (side(16), side(32), side(48));
        assert!(small < large && large < extra, "{small} {large} {extra}");
        let windir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
        assert_eq!(imp::overlay_of(&format!("{windir}\\System32\\notepad.exe")), 0);
        assert_eq!(imp::overlay_of("C:\\no\\such\\file.txt"), 0);
        // 1 is the mark of shared folders, 2 the shortcut arrow: every Windows has them.
        for px in [16, 32, 48] {
            let (size, rgba) = imp::overlay_picture(2, px).expect("the arrow");
            assert_eq!(rgba.len(), (size * size * 4) as usize);
            assert!(rgba.chunks_exact(4).any(|p| p[3] == 0) && rgba.chunks_exact(4).any(|p| p[3] != 0), "{px}: part of it is see-through");
        }
    }

    #[cfg(windows)]
    #[test]
    fn windows_has_icons_for_folders_and_text_files() {
        for key in ["/dir", "txt"] {
            let (size, rgba) = imp::icon_for(key, 16).expect(key);
            assert!(size >= 16, "{key}: {size}");
            assert_eq!(rgba.len(), (size * size * 4) as usize);
            assert!(rgba.chunks_exact(4).any(|p| p[3] != 0), "{key}: not fully transparent");
        }
    }
}
