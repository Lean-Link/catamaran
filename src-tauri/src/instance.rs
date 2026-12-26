//! Options > Operation > Main program: only one copy of Catamaran, and minimizing to the
//! notification area. Both are off by default and read from settings.toml when they matter.

use serde_json::Value;
use std::path::Path;
use tauri::{AppHandle, Manager};

fn option(dir: &Path, key: &str) -> bool {
    crate::settings::read_settings(dir)
        .ok()
        .and_then(|s| s.get("operation")?.get(key).and_then(Value::as_bool))
        .unwrap_or(false)
}

/// Shows the main window again, from the notification area, minimized or behind others.
fn bring_back(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
    let _ = app.remove_tray_by_id(TRAY);
}

// ---------- Only one copy ----------

/// Before anything else starts: true when a copy is running already, the option is on and that
/// copy was asked to come to the front. This one should then end. A copy is found by a named
/// event that every copy creates, so it also works for one started before the option was set.
#[cfg(windows)]
pub fn hand_over(identifier: &str) -> bool {
    let Some(appdata) = std::env::var_os("APPDATA") else { return false };
    option(&Path::new(&appdata).join(identifier), "singleInstance") && signal(&event_name(identifier))
}

#[cfg(windows)]
fn event_name(identifier: &str) -> Vec<u16> {
    format!("Local\\{identifier}.show").encode_utf16().chain(Some(0)).collect()
}

/// Sets the running copy's event; false when there is none.
#[cfg(windows)]
fn signal(name: &[u16]) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, ASFW_ANY};
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenEventW, SetEvent, EVENT_MODIFY_STATE};
    // SAFETY: `name` ends in a zero; the handle is checked and closed.
    unsafe {
        let event = OpenEventW(EVENT_MODIFY_STATE, 0, name.as_ptr());
        if event.is_null() {
            return false;
        }
        // Windows lets only the program in front hand the front to another one.
        let _ = AllowSetForegroundWindow(ASFW_ANY);
        let ok = SetEvent(event) != 0;
        CloseHandle(event);
        ok
    }
}

/// Calls `run` each time another copy signals, on a thread of its own that sleeps meanwhile.
#[cfg(windows)]
fn on_signal(name: &[u16], run: impl Fn() + Send + 'static) {
    use windows_sys::Win32::Foundation::WAIT_OBJECT_0;
    use windows_sys::Win32::System::Threading::{CreateEventW, WaitForSingleObject, INFINITE};
    // SAFETY: `name` ends in a zero; an automatic-reset event kept until the program ends.
    let event = unsafe { CreateEventW(std::ptr::null(), 0, 0, name.as_ptr()) } as usize;
    if event == 0 {
        return;
    }
    std::thread::spawn(move || {
        // SAFETY: the handle is never closed while this thread runs.
        while unsafe { WaitForSingleObject(event as _, INFINITE) } == WAIT_OBJECT_0 {
            run();
        }
    });
}

#[cfg(windows)]
pub fn listen(app: &AppHandle) {
    let handle = app.clone();
    on_signal(&event_name(&app.config().identifier), move || bring_back(&handle));
}

#[cfg(not(windows))]
pub fn hand_over(_identifier: &str) -> bool {
    false
}

#[cfg(not(windows))]
pub fn listen(_app: &AppHandle) {}

// ---------- Minimize to the notification area ----------

const TRAY: &str = "main";

/// Called when the main window changed its size: minimized with the option on, it leaves the
/// taskbar for an icon in the notification area. If the icon can't be made it stays there.
pub fn minimized(window: &tauri::WebviewWindow) {
    if !window.is_minimized().unwrap_or(false) {
        return;
    }
    let app = window.app_handle();
    let on = app.path().app_config_dir().is_ok_and(|dir| option(&dir, "minimizeToTray"));
    if on && app.tray_by_id(TRAY).is_none() && tray(app).is_ok() {
        let _ = window.hide();
    }
}

fn tray(app: &AppHandle) -> tauri::Result<()> {
    use tauri::menu::{Menu, MenuItem};
    use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
    let menu = Menu::with_items(
        app,
        &[
            &MenuItem::with_id(app, "tray-show", "Show Catamaran", true, None::<&str>)?,
            &MenuItem::with_id(app, "tray-quit", "Quit", true, None::<&str>)?,
        ],
    )?;
    let mut builder = TrayIconBuilder::with_id(TRAY)
        .tooltip("Catamaran")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, e| match e.id().as_ref() {
            "tray-show" => bring_back(app),
            // Like Files > Quit: the page saves the settings first.
            "tray-quit" => {
                use tauri::Emitter;
                let _ = app.emit_to("main", "tray-quit", ());
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, e| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                bring_back(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)?;
    Ok(())
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn a_second_copy_finds_the_first() {
        let name = event_name(&format!("catamaran.test.{}", std::process::id()));
        assert!(!signal(&name), "nothing runs yet");
        let (tx, rx) = std::sync::mpsc::channel();
        on_signal(&name, move || tx.send(()).unwrap());
        for _ in 0..2 {
            assert!(signal(&name));
            rx.recv_timeout(std::time::Duration::from_secs(5)).expect("the first copy is told each time");
        }
    }

    #[test]
    fn the_options_are_off_until_set() {
        let dir = std::env::temp_dir().join(format!("catamaran-instance-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(!option(&dir, "singleInstance"));
        std::fs::write(dir.join(crate::settings::FILE_NAME), "[operation]\nsingleInstance = true\n").unwrap();
        assert!(option(&dir, "singleInstance"));
        assert!(!option(&dir, "minimizeToTray"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
