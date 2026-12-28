pub mod archive;
mod assoc;
mod columns;
pub mod comments;
/// The control channel for the MCP server (named pipe → window), docs/mcp-server-design.md.
mod control;
mod dirtree;
pub mod file_icons;
mod instance;
mod journal;
mod plan;
mod review;
mod setup;
mod share;
mod ftp;
mod language;
mod plugins;
mod network;
mod preview;
pub mod file_ops;
mod fs_ops;
/// Public so tests/search.rs can run searches on real folders.
pub mod search;
mod settings;
mod spacemap;
/// Public so tests/dragdrop.rs can give the drop target real files.
pub mod dragdrop;
#[cfg(windows)]
mod shell_items;
/// Public so tests/shell_menu.rs can check the menus Windows builds for real files.
pub mod shell_menu;
/// Public so tests/sync.rs can compare and synchronize real folders.
pub mod sync;
mod system;
mod tcimport;
/// Public so tests/tools.rs can drive Change Attributes and Compare By Content.
pub mod thumbs;
pub mod tools;
mod watch;
/// Public so the integration tests (tests/viewer.rs) can drive the chunked reader directly.
pub mod viewer;

use tauri::Manager;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // The process that loads a plugin is this program too (docs/plugins-design.md).
    if plugins::host() {
        return;
    }
    // Renamed from DualPane: the settings kept under that name are taken over at the first start.
    if let Some(dir) = settings::default_config_dir() {
        settings::adopt_previous_config(&dir);
    }
    let context = tauri::generate_context!();
    // Options > Operation > Allow only one copy: the running one comes to the front instead.
    if instance::hand_over(&context.config().identifier) {
        return;
    }
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .manage(file_ops::OpState::default())
        .manage(file_ops::BackgroundOps::default())
        .manage(watch::Watchers::default())
        .manage(search::SearchState::default())
        .manage(spacemap::SpaceMapState::default())
        .manage(review::ReviewState::default())
        .manage(share::ShareState::default())
        .manage(dirtree::DirTreeState::default())
        .manage(system::ViewerWindows::default())
        .manage(viewer::ImageGrants::default())
        .manage(viewer::LineIndexes::default())
        .manage(preview::Previews::default())
        .manage(viewer::Finds::default())
        .manage(dragdrop::Answer::default())
        .manage(ftp::Connections::default())
        .manage(ftp::Saved::default())
        .manage(plugins::Places::default())
        .manage(control::ControlState::default())
        // F3 image mode: pictures load from dpimg URLs (viewer::view_image_url), read on a
        // worker thread, so no image passes through a command and the event loop never waits.
        .register_asynchronous_uri_scheme_protocol(viewer::IMAGE_SCHEME, |ctx, request, responder| {
            let app = ctx.app_handle().clone();
            let path = request.uri().path().to_string();
            tauri::async_runtime::spawn_blocking(move || {
                let grants = app.state::<viewer::ImageGrants>();
                responder.respond(viewer::serve_image(&grants, &path));
            });
        })
        .setup(|app| {
            control::start(app.handle().clone());
            plugins::setup(app.handle());
            instance::listen(app.handle());
            if let Some(window) = app.get_webview_window("main") {
                // The window starts hidden (tauri.conf.json) so it appears in its saved place
                // (Configuration > Save Position) without jumping there.
                system::restore_window(app.handle(), &window);
                let _ = window.show();
                disable_browser_keys(&window);
                #[cfg(windows)]
                dragdrop::listen(&window);
                // Closing the main window ends the program, viewer windows included.
                let handle = app.handle().clone();
                let main = window.clone();
                window.on_window_event(move |e| match e {
                    tauri::WindowEvent::Destroyed => handle.exit(0),
                    tauri::WindowEvent::Resized(_) => instance::minimized(&main),
                    _ => {}
                });
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            fs_ops::list_dir,
            fs_ops::home_dir,
            fs_ops::start_dirs,
            fs_ops::path_kind,
            fs_ops::list_drives,
            fs_ops::drive_space,
            fs_ops::short_names,
            fs_ops::open_path,
            viewer::view_open,
            viewer::view_lines,
            viewer::view_back,
            viewer::view_bytes,
            viewer::view_window,
            viewer::view_rows,
            viewer::view_find,
            viewer::view_find_cancel,
            viewer::view_text,
            viewer::view_image_url,
            viewer::view_page_url,
            viewer::view_charset,
            preview::preview_show,
            preview::preview_move,
            preview::preview_hide,
            fs_ops::dir_size,
            columns::column_values,
            comments::read_comments,
            comments::read_comments_of,
            comments::set_item_comment,
            file_ops::transfer,
            file_ops::delete_entries,
            file_ops::cancel_op,
            file_ops::resolve_conflict,
            file_ops::create_folder,
            file_ops::create_file,
            file_ops::non_empty_dirs,
            file_ops::rename_entry,
            archive::list_archive,
            archive::extract,
            archive::extract_to_temp,
            archive::pack,
            archive::unpack,
            archive::archive_add,
            archive::archive_delete,
            archive::archive_copy,
            archive::test_archive,
            archive::unlock_archive,
            archive::run_packer,
            file_icons::file_type_icons,
            file_icons::file_icons,
            file_icons::overlay_icons,
            thumbs::thumbnails,
            dirtree::dirtree_load,
            dirtree::dirtree_scan,
            dirtree::dirtree_cancel,
            dirtree::dirtree_find,
            search::search_start,
            search::search_cancel,
            search::search_restat,
            spacemap::spacemap_scan,
            spacemap::spacemap_view,
            spacemap::spacemap_refresh,
            spacemap::spacemap_close,
            settings::load_settings,
            settings::save_settings,
            settings::settings_path,
            watch::watch_dir,
            system::edit_file,
            system::open_terminal,
            system::run_command,
            system::special_dir,
            system::exit_app,
            system::window_rect,
            system::open_devtools,
            system::set_volume_label,
            system::system_info,
            system::short_date_pattern,
            system::open_viewer_window,
            system::viewer_window_file,
            system::open_search_window,
            network::net_computers,
            network::net_shares,
            network::net_connect_dialog,
            network::net_disconnect_dialog,
            network::net_share_folder,
            network::net_shared,
            network::net_unshare,
            ftp::ftp_connect,
            ftp::ftp_cancel_connect,
            ftp::ftp_disconnect,
            ftp::ftp_list,
            ftp::ftp_make_folder,
            ftp::ftp_rename,
            ftp::ftp_temp_copy,
            ftp::ftp_download,
            ftp::ftp_upload,
            ftp::ftp_delete,
            ftp::ftp_save_password,
            language::language_files,
            language::language_read,
            language::language_new,
            plugins::plugins_configure,
            plugins::plugin_inspect,
            plugins::plugin_sums,
            plugins::plugin_settings,
            plugins::plugin_values,
            plugins::plugin_viewer_for,
            plugins::plugin_show,
            plugins::place_connect,
            plugins::plugin_answer,
            plugins::place_disconnect,
            plugins::place_list,
            plugins::place_make_folder,
            plugins::place_rename,
            plugins::place_temp_copy,
            plugins::place_download,
            plugins::place_upload,
            plugins::place_delete,
            ftp::ftp_file_stamp,
            ftp::ftp_read_list,
            ftp::ftp_rename_password,
            ftp::logins_state,
            ftp::logins_unlock,
            ftp::logins_lock,
            ftp::logins_names,
            ftp::logins_change_master,
            ftp::logins_delete_all,
            dragdrop::folders_among,
            dragdrop::drag_answer,
            dragdrop::drag_files,
            dragdrop::clipboard_put_files,
            dragdrop::clipboard_files,
            dragdrop::clipboard_done,
            shell_menu::shell_context_menu,
            shell_menu::shell_invoke_verb,
            tools::set_attributes,
            tools::compare_files,
            tools::create_checksums,
            tools::verify_checksums,
            tools::split_file,
            tools::combine_files,
            tools::encode_files,
            tools::decode_files,
            tools::decode_to_temp,
            tools::save_name_list,
            tools::load_name_list,
            sync::sync_scan,
            sync::sync_apply,
            journal::journal_list,
            journal::journal_undo,
            plan::plan_check,
            plan::plan_apply,
            review::review_text,
            review::review_folder,
            review::review_cancel,
            review::review_pdf,
            tcimport::tc_import_read,
            tcimport::tc_import_usual,
            setup::mcp_program,
            share::share_addresses,
            share::share_start,
            share::share_stop,
            share::share_status,
            shell_menu::wheel_scroll_lines,
            show_print_dialog,
            system::open_with_command,
            system::start_entry,
            assoc::association_get,
            assoc::association_set,
            assoc::association_remove,
            assoc::open_default_apps,
            assoc::pick_file,
            control::control_ready,
            control::control_reply,
            control::control_disconnect,
            control::control_write_schema,
        ])
        .run(context)
        .expect("error while running the application");
}

/// Files > Print and the Lister's Print: Windows' print dialog with a preview of what the page
/// shows under `@media print` (printing.js). Tauri's own `window.print` only runs a script.
#[cfg(windows)]
#[tauri::command]
async fn show_print_dialog(window: tauri::WebviewWindow) -> Result<(), String> {
    // (async: on the main thread this would wait for itself)
    use webview2_com::Microsoft::Web::WebView2::Win32::{ICoreWebView2_16, COREWEBVIEW2_PRINT_DIALOG_KIND_BROWSER};
    use windows::core::Interface;
    let (tx, rx) = std::sync::mpsc::channel();
    window
        .with_webview(move |webview| unsafe {
            let shown = webview
                .controller()
                .CoreWebView2()
                .and_then(|core| core.cast::<ICoreWebView2_16>())
                .and_then(|core| core.ShowPrintUI(COREWEBVIEW2_PRINT_DIALOG_KIND_BROWSER));
            let _ = tx.send(shown.map_err(|e| e.message()));
        })
        .map_err(|e| e.to_string())?;
    rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap_or(Ok(()))
}

#[cfg(not(windows))]
#[tauri::command]
fn show_print_dialog(window: tauri::WebviewWindow) -> Result<(), String> {
    window.print().map_err(|e| e.to_string())
}

/// Turns off WebView2's browser shortcuts (F5 reload, Ctrl+P print, Ctrl+F find, Ctrl+Num +/-
/// zoom, F12 devtools…) so every key reaches the app's own key handler, and a stray F5 can
/// never reload the page and lose both panels. Tauri has no option for it, so it's set on the
/// WebView2 settings directly.
#[cfg(windows)]
pub(crate) fn disable_browser_keys(window: &tauri::WebviewWindow) {
    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Settings3;
    use windows::core::Interface;
    let _ = window.with_webview(|webview| unsafe {
        let Ok(core) = webview.controller().CoreWebView2() else { return };
        let Ok(settings) = core.Settings() else { return };
        if let Ok(settings) = settings.cast::<ICoreWebView2Settings3>() {
            let _ = settings.SetAreBrowserAcceleratorKeysEnabled(false);
        }
    });
}

#[cfg(not(windows))]
pub(crate) fn disable_browser_keys(_window: &tauri::WebviewWindow) {}
