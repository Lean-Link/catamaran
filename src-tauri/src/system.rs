//! Commands that start other programs or control the app itself.

use std::process::Command;
use tauri::{AppHandle, Emitter, Manager};

// ---------- Configuration > Save Position ----------

/// The main window's place (outer top-left corner) and size (inner, without the frame) in
/// physical pixels (settings.toml `[window]`). Size is the inner one because `set_size`, used
/// at start, sets the inner size: saving the outer one grew the window by its frame each time.
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    #[serde(default)]
    pub maximized: bool,
}

/// Configuration > Save Position: where the main window is now. The frontend stores it in the
/// settings; `restore_window` puts the window there at the next start.
#[tauri::command]
pub fn window_rect(window: tauri::WebviewWindow) -> Result<WindowRect, String> {
    rect_of(&window)
}

fn rect_of(window: &tauri::WebviewWindow) -> Result<WindowRect, String> {
    let pos = window.outer_position().map_err(|e| e.to_string())?;
    let size = window.inner_size().map_err(|e| e.to_string())?;
    let maximized = window.is_maximized().unwrap_or(false);
    Ok(WindowRect { x: pos.x, y: pos.y, width: size.width, height: size.height, maximized })
}

/// At start: the saved place and size, if the window would still be on a screen that's there
/// (a monitor may have been unplugged since). Otherwise the default place stays.
pub fn restore_window(app: &AppHandle, window: &tauri::WebviewWindow) {
    let Ok(dir) = app.path().app_config_dir() else { return };
    let Ok(settings) = crate::settings::read_settings(&dir) else { return };
    let Some(rect) = settings.get("window").and_then(|v| serde_json::from_value::<WindowRect>(v.clone()).ok()) else {
        return;
    };
    put_window(window, rect);
}

/// Moves the window to `rect` if that is on a screen; says whether it did.
fn put_window(window: &tauri::WebviewWindow, rect: WindowRect) -> bool {
    if rect.width < 320 || rect.height < 240 {
        return false;
    }
    // At least the top left part (title bar) must be on one of the monitors.
    let (cx, cy) = (rect.x + 60, rect.y + 16);
    let on_screen = window.available_monitors().unwrap_or_default().iter().any(|m| {
        let (p, s) = (m.position(), m.size());
        cx >= p.x && cy >= p.y && cx < p.x + s.width as i32 && cy < p.y + s.height as i32
    });
    if !on_screen {
        return false;
    }
    let _ = window.set_size(tauri::PhysicalSize::new(rect.width, rect.height));
    let _ = window.set_position(tauri::PhysicalPosition::new(rect.x, rect.y));
    if rect.maximized {
        let _ = window.maximize();
    }
    true
}

/// The user's Windows short-date pattern, such as `dd-MMM-yy` or `M/d/yyyy`. The Date column
/// takes its order and separator from it. Empty where it can't be read (other systems).
#[tauri::command]
pub fn short_date_pattern() -> String {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Globalization::{GetLocaleInfoEx, LOCALE_SSHORTDATE};
        let mut buf = [0u16; 128];
        // A null locale name is the user's default locale.
        let n = unsafe { GetLocaleInfoEx(std::ptr::null(), LOCALE_SSHORTDATE, buf.as_mut_ptr(), buf.len() as i32) };
        if n > 1 {
            return String::from_utf16_lossy(&buf[..n as usize - 1]);
        }
    }
    String::new()
}

/// The program to start from an Options setting: trimmed, surrounding quotes removed (a path
/// pasted as `"C:\Program Files\x\x.exe"`), None when empty.
fn program_from_setting(setting: Option<&str>) -> Option<String> {
    let program = setting?.trim().trim_matches('"').trim();
    (!program.is_empty()).then(|| program.to_string())
}

/// F4 (and F3 with an external viewer): opens `path` in `editor`, a program name found on
/// PATH (`notepad.exe`) or a full path, from Options > Edit/View. Without one: Notepad on
/// Windows, the default app elsewhere.
#[tauri::command]
pub fn edit_file(app: AppHandle, path: String, editor: Option<String>) -> Result<(), String> {
    let program = program_from_setting(editor.as_deref());
    #[cfg(windows)]
    {
        let _ = app;
        let program = program.unwrap_or_else(|| "notepad.exe".to_string());
        Command::new(&program)
            .arg(&path)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Couldn't start {program}: {e}"))
    }
    #[cfg(not(windows))]
    {
        use tauri_plugin_opener::OpenerExt;
        match program {
            Some(program) => Command::new(&program)
                .arg(&path)
                .spawn()
                .map(|_| ())
                .map_err(|e| format!("Couldn't start {program}: {e}")),
            None => app.opener().open_path(path, None::<&str>).map_err(|e| e.to_string()),
        }
    }
}

/// Files > Internal Associations: starts the user's command line for `path`, in its folder.
#[tauri::command]
pub fn open_with_command(path: String, command: String) -> Result<(), String> {
    let args = catamaran_core::packers::open_with(&command, &path)?;
    let mut cmd = Command::new(&args[0]);
    cmd.args(&args[1..]);
    if let Some(dir) = std::path::Path::new(&path).parent().filter(|d| d.is_dir()) {
        cmd.current_dir(dir);
    }
    cmd.spawn().map(|_| ()).map_err(|e| format!("Couldn't start {}: {e}", args[0]))
}

/// The Start menu's own entries: starts `command` (core/src/launch.rs) in `dir`. Windows opens it,
/// as from the Start menu's Run box, so documents, links and programs that ask for administrator
/// rights work too.
#[tauri::command]
pub async fn start_entry(command: String, dir: String, shown: catamaran_core::launch::Shown) -> Result<(), String> {
    use catamaran_core::launch;
    let args = launch::program(&command, &shown)?;
    let folder = launch::start_folder(&dir, &shown);
    tauri::async_runtime::spawn_blocking(move || open_with_shell(&args, &folder)).await.map_err(|e| e.to_string())?
}

#[cfg(windows)]
fn open_with_shell(args: &[String], folder: &str) -> Result<(), String> {
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let (program, rest) = (HSTRING::from(&args[0]), HSTRING::from(catamaran_core::launch::quote(&args[1..])));
    let folder = HSTRING::from(folder);
    // SAFETY: the strings outlive the call; OLE is started and ended on this thread.
    let code = unsafe {
        let ole = OleInitialize(None).is_ok();
        let code = ShellExecuteW(None, PCWSTR::null(), &program, &rest, &folder, SW_SHOWNORMAL).0 as isize;
        if ole {
            OleUninitialize();
        }
        code
    };
    match code {
        c if c > 32 => Ok(()),
        // The user said No to Windows' question for administrator rights.
        5 => Err(format!("{}: Windows refused to start it", args[0])),
        2 | 3 => Err(format!("{}: not found", args[0])),
        _ => Err(format!("Couldn't start {}: {}", args[0], std::io::Error::last_os_error())),
    }
}

#[cfg(not(windows))]
fn open_with_shell(args: &[String], folder: &str) -> Result<(), String> {
    Command::new(&args[0]).args(&args[1..]).current_dir(folder).spawn().map(|_| ()).map_err(|e| format!("Couldn't start {}: {e}", args[0]))
}

/// Opens a command prompt window in `path`.
#[tauri::command]
pub fn open_terminal(path: String) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NEW_CONSOLE: u32 = 0x10;
        Command::new("cmd.exe")
            .current_dir(&path)
            .creation_flags(CREATE_NEW_CONSOLE)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Couldn't open a command prompt in {path}: {e}"))
    }
    // macOS: Terminal; Linux: the first terminal program that starts (core, launch.rs).
    #[cfg(not(windows))]
    {
        for args in catamaran_core::launch::terminal_candidates(std::env::consts::OS, &path) {
            if Command::new(&args[0]).args(&args[1..]).current_dir(&path).spawn().is_ok() {
                return Ok(());
            }
        }
        Err(format!("No terminal program could be started in {path}"))
    }
}

/// Runs a command line typed into the app's command line, in the active panel's folder.
/// It gets its own console window, which closes when the command ends; with `keep_open`
/// (Shift+Enter) the window stays open so the output can be read.
#[tauri::command]
pub fn run_command(cwd: String, line: String, keep_open: bool) -> Result<(), String> {
    let line = line.trim();
    if line.is_empty() {
        return Ok(());
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NEW_CONSOLE: u32 = 0x10;
        Command::new("cmd.exe")
            .current_dir(&cwd)
            .arg(if keep_open { "/k" } else { "/c" })
            // Passed as typed, so quotes and special characters reach cmd unchanged.
            .raw_arg(line)
            .creation_flags(CREATE_NEW_CONSOLE)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Couldn't run \"{line}\": {e}"))
    }
    #[cfg(not(windows))]
    {
        let _ = keep_open;
        Command::new("sh")
            .current_dir(&cwd)
            .args(["-c", line])
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Couldn't run \"{line}\": {e}"))
    }
}

/// Location of a well-known folder: "home", "desktop", "documents" or "downloads".
#[tauri::command]
pub fn special_dir(app: AppHandle, name: String) -> Result<String, String> {
    let paths = app.path();
    let dir = match name.as_str() {
        "home" => paths.home_dir(),
        "desktop" => paths.desktop_dir(),
        "documents" => paths.document_dir(),
        "downloads" => paths.download_dir(),
        other => return Err(format!("Unknown folder '{other}'")),
    };
    dir.map(|p| p.display().to_string()).map_err(|e| e.to_string())
}

/// F12 in development builds: WebView2's own F12 is off (see lib.rs), so the app opens the
/// developer tools itself. Does nothing in release builds.
#[tauri::command]
pub fn open_devtools(window: tauri::WebviewWindow) {
    #[cfg(debug_assertions)]
    window.open_devtools();
    #[cfg(not(debug_assertions))]
    let _ = window;
}

/// Files > Quit and the Alt+F4 button.
#[tauri::command]
pub fn exit_app(app: AppHandle) {
    app.exit(0);
}


// ---------- Commands > Volume Label, System Information ----------

/// Commands > Volume Label: sets the label of the drive holding `path` ("" removes it). Windows
/// usually asks for administrator rights for the system drive; that error is passed on.
#[tauri::command]
pub fn set_volume_label(path: String, label: String) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::SetVolumeLabelW;
        let root = volume_root(&path).ok_or_else(|| format!("{path}: no drive letter"))?;
        let w = |s: &str| std::ffi::OsStr::new(s).encode_wide().chain(Some(0)).collect::<Vec<u16>>();
        let (root_w, label_w) = (w(&root), w(label.trim()));
        if unsafe { SetVolumeLabelW(root_w.as_ptr(), label_w.as_ptr()) } == 0 {
            let e = std::io::Error::last_os_error();
            return Err(if e.raw_os_error() == Some(5) {
                format!("Windows refused to change the label of {root} (administrator rights needed)")
            } else {
                format!("Couldn't change the label of {root}: {e}")
            });
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = (path, label);
        Err("Changing volume labels isn't supported on this system".into())
    }
}

/// `C:\x\y` -> `C:\`.
#[cfg(windows)]
fn volume_root(path: &str) -> Option<String> {
    let b = path.as_bytes();
    (b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':').then(|| format!("{}:\\", (b[0] as char).to_ascii_uppercase()))
}

#[derive(serde::Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SysInfo {
    os: String,
    computer: String,
    user: String,
    cpu: String,
    cpus: usize,
    memory_total: u64,
    memory_free: u64,
    uptime_secs: u64,
}

/// Commands > System Information: Windows version, computer, user, processor and memory.
#[tauri::command]
pub fn system_info() -> SysInfo {
    let env = |k: &str| std::env::var(k).unwrap_or_default();
    let mut info = SysInfo {
        computer: env(if cfg!(windows) { "COMPUTERNAME" } else { "HOSTNAME" }),
        user: env(if cfg!(windows) { "USERNAME" } else { "USER" }),
        cpu: env("PROCESSOR_IDENTIFIER"),
        cpus: std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1),
        ..Default::default()
    };
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use windows_sys::Win32::System::SystemInformation::{GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX};
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        info.os = Command::new("cmd.exe")
            .args(["/c", "ver"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_else(|_| "Windows".into());
        let mut m: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
        m.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
        if unsafe { GlobalMemoryStatusEx(&mut m) } != 0 {
            info.memory_total = m.ullTotalPhys;
            info.memory_free = m.ullAvailPhys;
        }
        info.uptime_secs = unsafe { GetTickCount64() } / 1000;
    }
    #[cfg(not(windows))]
    {
        info.os = std::env::consts::OS.to_string();
    }
    info
}

// ---------- F3 viewer windows ----------

/// Files each open viewer window shows first, by window label (read once by the window).
#[derive(Default)]
pub struct ViewerWindows {
    next: std::sync::atomic::AtomicU32,
    pending: std::sync::Mutex<std::collections::HashMap<String, serde_json::Value>>,
}

/// F3: opens the built-in viewer (Lister) in a window of its own, titled with the file name, so
/// it can be moved, resized, Alt+Tabbed to, and several can be open at once. `file` is
/// { path, title }; the window picks it up with `viewer_window_file`. Returns the window label.
/// `place` is where the last Lister was closed (main gets it as the event `viewer-place`).
///
/// This must stay `async`: Tauri runs a synchronous command on the main thread, and building
/// a window there waits for the very event loop it blocks, so on Windows the app froze
/// (pressing F3 on a picture hung both windows). As an async command it runs on a worker
/// thread and the event loop stays free. The file is routed first (its first 8 KB only, on a
/// blocking-pool thread): the window gets `view` with the starting mode, so an image opens
/// straight in image mode without any text being read.
#[tauri::command]
pub async fn open_viewer_window(app: AppHandle, state: tauri::State<'_, ViewerWindows>, mut file: serde_json::Value, place: Option<WindowRect>) -> Result<String, String> {
    use std::sync::atomic::Ordering;
    if let Some(path) = file.get("path").and_then(|p| p.as_str()).map(str::to_string) {
        let routed = tauri::async_runtime::spawn_blocking(move || crate::viewer::route_path(&path))
            .await
            .map_err(|e| e.to_string())?;
        // An unreadable file still gets its window, which shows the error.
        if let (Ok(view), Some(obj)) = (routed, file.as_object_mut()) {
            obj.insert("view".into(), serde_json::to_value(view).map_err(|e| e.to_string())?);
        }
    }
    let n = state.next.fetch_add(1, Ordering::SeqCst) + 1;
    let label = format!("viewer-{n}");
    let title = file.get("title").and_then(|t| t.as_str()).unwrap_or("").to_string();
    if let Ok(mut map) = state.pending.lock() {
        map.insert(label.clone(), file);
    }
    // Placed over the main window, a little offset per window so several don't hide each other.
    let mut builder = tauri::WebviewWindowBuilder::new(&app, &label, tauri::WebviewUrl::App("viewer.html".into()))
        .title(format!("Lister - [{title}]"))
        .inner_size(960.0, 720.0)
        .min_inner_size(360.0, 240.0)
        .visible(place.is_none()) // shown below, once it is in its place
        .focused(true);
    if let Some(main) = app.get_webview_window("main") {
        if let (Ok(pos), Ok(scale)) = (main.outer_position(), main.scale_factor()) {
            let step = 24.0 * ((n - 1) % 8) as f64;
            builder = builder.position(pos.x as f64 / scale + 40.0 + step, pos.y as f64 / scale + 40.0 + step);
        }
    }
    let window = builder.build().map_err(|e| format!("Couldn't open the viewer window: {e}"))?;
    if let Some(mut rect) = place {
        // Beside the Listers already open, so none hides another.
        let others = app.webview_windows().keys().filter(|l| l.starts_with("viewer-") && **l != label).count() as i32;
        rect.x += 24 * (others % 8);
        rect.y += 24 * (others % 8);
        put_window(&window, rect);
        let _ = window.show();
        let _ = window.set_focus();
    }
    crate::disable_browser_keys(&window);
    // Closing a viewer gives the keyboard back to the main window, as the original does.
    let (handle, own) = (app.clone(), window.clone());
    window.on_window_event(move |e| {
        if let tauri::WindowEvent::CloseRequested { .. } = e {
            if let (Ok(rect), false) = (rect_of(&own), own.is_minimized().unwrap_or(false)) {
                let _ = handle.emit_to("main", "viewer-place", rect);
            }
        }
        if let tauri::WindowEvent::Destroyed = e {
            if let Some(main) = handle.get_webview_window("main") {
                let _ = main.set_focus();
            }
        }
    });
    Ok(label)
}

/// Commands > Search in Separate Process: the Search dialog in a window of its own. `data` is
/// { folder, searches }, picked up with `viewer_window_file`. (async: see `open_viewer_window`)
#[tauri::command]
pub async fn open_search_window(app: AppHandle, state: tauri::State<'_, ViewerWindows>, data: serde_json::Value) -> Result<(), String> {
    let n = state.next.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
    let label = format!("search-{n}");
    if let Ok(mut map) = state.pending.lock() {
        map.insert(label.clone(), data);
    }
    let window = tauri::WebviewWindowBuilder::new(&app, &label, tauri::WebviewUrl::App("search.html".into()))
        .title("Search - Catamaran")
        .inner_size(820.0, 640.0)
        .min_inner_size(560.0, 440.0)
        .focused(true)
        .build()
        .map_err(|e| format!("Couldn't open the search window: {e}"))?;
    crate::disable_browser_keys(&window);
    // A search still running would go on without anyone to see it.
    let handle = app.clone();
    window.on_window_event(move |e| {
        if let tauri::WindowEvent::Destroyed = e {
            handle.state::<crate::search::SearchState>().cancel(&label);
        }
    });
    Ok(())
}

/// The file a viewer window was opened for (asked once by viewer.html).
#[tauri::command]
pub fn viewer_window_file(window: tauri::WebviewWindow, state: tauri::State<'_, ViewerWindows>) -> Option<serde_json::Value> {
    state.pending.lock().ok()?.remove(window.label())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editor_setting_becomes_a_program() {
        assert_eq!(program_from_setting(None), None);
        assert_eq!(program_from_setting(Some("   ")), None);
        assert_eq!(program_from_setting(Some("\"\"")), None);
        assert_eq!(program_from_setting(Some(" notepad.exe ")).as_deref(), Some("notepad.exe"));
        assert_eq!(
            program_from_setting(Some("\"C:\\Program Files\\Ed\\ed.exe\"")).as_deref(),
            Some("C:\\Program Files\\Ed\\ed.exe")
        );
    }
}
