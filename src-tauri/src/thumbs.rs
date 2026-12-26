//! Show > Thumbnail View: small pictures of files as Explorer shows them (its thumbnail cache and
//! handlers, so also videos, PDFs and whatever else Windows can preview), and the file's large icon
//! where there is none. The pixels go to the window as raw bytes, not JSON: thumbs.js draws them.

/// One picture: width, height, RGBA rows top to bottom.
pub type Pixels = (u32, u32, Vec<u8>);

/// Most items per call; the window asks in small batches, so what's on screen comes first.
const MAX_BATCH: usize = 64;

/// Pictures of `paths`, at most `size` px each way, one after the other: width and height as
/// little-endian u32, then the RGBA bytes (0 × 0 for an item without a picture).
/// `pictures_only`: thumbnails for picture files only, icons for the rest.
#[tauri::command]
pub async fn thumbnails(paths: Vec<String>, size: u32, pictures_only: bool) -> Result<tauri::ipc::Response, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut out = Vec::new();
        for (w, h, rgba) in pictures(&paths[..paths.len().min(MAX_BATCH)], size.clamp(16, 512), pictures_only) {
            out.extend_from_slice(&w.to_le_bytes());
            out.extend_from_slice(&h.to_le_bytes());
            out.extend_from_slice(&rgba);
        }
        tauri::ipc::Response::new(out)
    })
    .await
    .map_err(|e| e.to_string())
}

/// Files Windows' own picture codecs read.
#[cfg_attr(not(windows), allow(dead_code))] // used by the Windows code only
pub(crate) fn is_picture(path: &str) -> bool {
    const EXTS: &[&str] = &["jpg", "jpeg", "jpe", "jfif", "png", "gif", "bmp", "dib", "webp", "ico", "tif", "tiff", "heic", "heif", "avif", "jxr", "wdp", "svg"];
    std::path::Path::new(path).extension().and_then(|e| e.to_str()).is_some_and(|e| EXTS.iter().any(|x| x.eq_ignore_ascii_case(e)))
}

#[cfg(windows)]
fn pictures(paths: &[String], size: u32, pictures_only: bool) -> Vec<Pixels> {
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
    unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let list = paths.iter().map(|p| picture(p, size, pictures_only).unwrap_or_default()).collect();
        if com {
            CoUninitialize();
        }
        list
    }
}

#[cfg(windows)]
unsafe fn picture(path: &str, size: u32, pictures_only: bool) -> Option<Pixels> {
    use std::os::windows::fs::MetadataExt;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::SIZE;
    use windows::Win32::Graphics::Gdi::{DeleteObject, HGDIOBJ};
    use windows::Win32::UI::Shell::{IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_ICONONLY, SIIGBF_INCACHEONLY, SIIGBF_RESIZETOFIT};
    // FILE_ATTRIBUTE_OFFLINE | RECALL_ON_OPEN | RECALL_ON_DATA_ACCESS: files kept in the cloud.
    const NOT_HERE: u32 = 0x1000 | 0x4_0000 | 0x40_0000;

    let p = std::path::Path::new(path);
    if !p.is_absolute() {
        return None;
    }
    let meta = std::fs::symlink_metadata(p).ok()?;
    let wide: Vec<u16> = path.replace('/', "\\").encode_utf16().chain(Some(0)).collect();
    let item: IShellItemImageFactory = SHCreateItemFromParsingName(PCWSTR(wide.as_ptr()), None).ok()?;
    let size = SIZE { cx: size as i32, cy: size as i32 };
    let icon_only = pictures_only && !is_picture(path);
    let bitmap = if icon_only {
        item.GetImage(size, SIIGBF_ICONONLY)
    } else if meta.file_attributes() & NOT_HERE != 0 {
        // Never download a file just to draw it: what the cache has, else the icon.
        item.GetImage(size, SIIGBF_RESIZETOFIT | SIIGBF_INCACHEONLY).or_else(|_| item.GetImage(size, SIIGBF_ICONONLY))
    } else {
        item.GetImage(size, SIIGBF_RESIZETOFIT)
    }
    .ok()?;
    let pixels = crate::file_icons::bitmap_pixels(bitmap);
    let _ = DeleteObject(HGDIOBJ(bitmap.0));
    let (w, h, mut bgra) = pixels?;
    let has_alpha = bgra.chunks_exact(4).any(|p| p[3] != 0);
    for px in bgra.chunks_exact_mut(4) {
        px.swap(0, 2); // BGRA -> RGBA
        match px[3] {
            _ if !has_alpha => px[3] = 255,
            0 | 255 => {}
            // The shell's bitmaps have the alpha multiplied in; a canvas wants it apart.
            a => px[..3].iter_mut().for_each(|c| *c = (*c as u32 * 255 / a as u32).min(255) as u8),
        }
    }
    Some((w, h, bgra))
}

#[cfg(not(windows))]
fn pictures(paths: &[String], _size: u32, _pictures_only: bool) -> Vec<Pixels> {
    paths.iter().map(|_| Pixels::default()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picture_files_are_told_by_extension() {
        assert!(is_picture("C:\\a\\B.JPG") && is_picture("x.webp"));
        assert!(!is_picture("C:\\a\\film.mp4") && !is_picture("C:\\jpg"));
    }

    /// A 64 × 32 red bitmap comes back small, red and not distorted; other files get an icon.
    #[cfg(windows)]
    #[test]
    fn a_picture_and_an_icon() {
        let dir = std::env::temp_dir().join(format!("catamaran-thumbs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (w, h) = (64u32, 32u32);
        let mut bmp = b"BM".to_vec();
        for v in [54 + w * h * 3, 0, 54, 40, w, h, 1 | 24 << 16, 0, w * h * 3, 0, 0, 0, 0] {
            bmp.extend_from_slice(&v.to_le_bytes());
        }
        bmp.extend([0u8, 0, 255].repeat((w * h) as usize));
        std::fs::write(dir.join("red.bmp"), bmp).unwrap();
        std::fs::write(dir.join("a.txt"), "text").unwrap();
        let paths: Vec<String> = ["red.bmp", "a.txt", "missing.txt"].iter().map(|n| dir.join(n).display().to_string()).collect();
        let list = pictures(&paths, 48, false);
        let (w, h, rgba) = &list[0];
        assert_eq!((*w, *h, rgba.len()), (48, 24, 48 * 24 * 4));
        let mid = &rgba[(12 * 48 + 24) * 4..][..4];
        assert!(mid[0] > 240 && mid[1] < 15 && mid[2] < 15 && mid[3] == 255, "{mid:?}");
        assert!(list[1].0 > 0 && list[1].2.len() == (list[1].0 * list[1].1 * 4) as usize);
        assert_eq!(list[2], Pixels::default());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
