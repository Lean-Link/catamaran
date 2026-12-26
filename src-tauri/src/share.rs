//! Tauri commands over `catamaran_core::share`: the one phone share this window can run.
//! The rules (one folder, token, local network only, uploads only when ticked) are kept by
//! the core crate; see `docs/phone-link-design.md`.

use crate::journal::{Kind, Replaced};
use catamaran_core::share::{self, QrModules, Share, ShareOptions, UploadHook};
use serde::Serialize;
use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter, State};

/// Who the journal's entries for uploads are from.
const PHONE: &str = "Phone";

#[derive(Default)]
pub struct ShareState(Mutex<Option<Share>>);

#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ShareStatus {
    on: bool,
    /// The address for the phone, with the token.
    url: String,
    folder: String,
    uploads: bool,
    /// Devices that asked for something in the last 45 seconds.
    devices: usize,
    /// Files sent to and received from phones since the start.
    sent: u64,
    received: u64,
    /// True once: the share stopped by itself after its idle time.
    ended: bool,
    /// The QR code of `url`, when asked for.
    qr: Option<QrModules>,
}

fn status_of(share: &Share, qr: bool) -> ShareStatus {
    let url = share.url();
    let (sent, received) = share.counts();
    ShareStatus {
        on: true,
        qr: if qr { share::qr_modules(&url).ok() } else { None },
        url,
        folder: share.folder().display().to_string(),
        uploads: share.uploads(),
        devices: share.devices(),
        sent,
        received,
        ended: false,
    }
}

/// The addresses a share can listen on: this PC's addresses on the local network, then
/// loopback (this PC only: for trying the page out before a phone is involved).
#[tauri::command]
pub fn share_addresses() -> Vec<String> {
    share::local_addresses().into_iter().chain([IpAddr::V4(Ipv4Addr::LOCALHOST)]).map(|ip| ip.to_string()).collect()
}

/// Starts sharing `path` (a running share is stopped first). `address`: one of
/// `share_addresses`; none: the first. Only the user's click on Start calls this.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub fn share_start(app: AppHandle, state: State<ShareState>, path: String, uploads: bool, address: Option<String>, port: u16, max_mb: u64, idle_minutes: u64) -> Result<ShareStatus, String> {
    let allowed = share_addresses();
    let address = match address {
        Some(a) if allowed.contains(&a) => a,
        Some(a) => return Err(format!("{a} is not an address of this PC on the local network")),
        None => allowed.first().cloned().ok_or("This PC has no address on a local network")?,
    };
    let bind: IpAddr = address.parse().map_err(|_| "Bad address".to_string())?;
    let options = ShareOptions {
        folder: PathBuf::from(&path),
        bind,
        port: if port >= 1024 { port } else { 0 },
        uploads,
        max_upload: max_mb.clamp(1, 65_536) * 1024 * 1024,
        idle: (idle_minutes > 0).then(|| Duration::from_secs(idle_minutes.min(1440) * 60)),
    };
    let hook: UploadHook = {
        let app = app.clone();
        Arc::new(move |file| {
            let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            // Into the journal, so the upload can be undone like any new file.
            let mut recorder = crate::journal::recorder(&app);
            recorder.created(file, Replaced::Nothing);
            let place = file.parent().map(|p| p.display().to_string()).unwrap_or_default();
            crate::journal::add_as(&app, PHONE, Kind::NewFile, format!("Upload from a phone: {name}"), &place, 1, recorder);
            let _ = app.emit("share-upload", name);
        })
    };
    let mut slot = state.0.lock().map_err(|e| e.to_string())?;
    *slot = None; // stops a share that is on
    let share = Share::start(options, Some(hook))?;
    let status = status_of(&share, true);
    *slot = Some(share);
    Ok(status)
}

#[tauri::command]
pub fn share_stop(state: State<ShareState>) -> Result<(), String> {
    *state.0.lock().map_err(|e| e.to_string())? = None;
    Ok(())
}

/// The running share, or `on: false`. A share that stopped by itself is cleared here and
/// reported once with `ended`.
#[tauri::command]
pub fn share_status(state: State<ShareState>, qr: bool) -> Result<ShareStatus, String> {
    let mut slot = state.0.lock().map_err(|e| e.to_string())?;
    match slot.as_ref() {
        Some(share) if share.running() => Ok(status_of(share, qr)),
        Some(_) => {
            *slot = None;
            Ok(ShareStatus { ended: true, ..ShareStatus::default() })
        }
        None => Ok(ShareStatus::default()),
    }
}
