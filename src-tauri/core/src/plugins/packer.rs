//! Archives that a packer plugin (WCX) reads and writes, as one more source of archive.rs.

use super::{Host, Next, Plugin};
use crate::archive::times::civil_ms;
use crate::archive::{Each, Item};
use crate::file_ops::{Job, OpError};
use serde_json::{json, Value};
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

pub struct Packed {
    host: Host,
    pub items: Vec<Item>,
}

/// DOS date and time in one number.
fn dos_ms(t: i64) -> Option<i64> {
    let bits = |at: u32, n: u32| (t >> at) & ((1 << n) - 1);
    (t & 0xFFFF_0000 != 0).then(|| civil_ms([bits(25, 7) + 1980, bits(21, 4), bits(16, 5), bits(11, 5), bits(5, 6), bits(0, 5) * 2]))
}

/// A folder of our own for what the plugin unpacks, removed with everything in it.
struct Temp(PathBuf);

impl Temp {
    fn new() -> std::io::Result<Self> {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = crate::archive::temp_root().join(format!("plugin-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        fs::create_dir_all(&dir)?;
        Ok(Self(dir))
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Packed {
    pub fn open(archive: &Path, plugin: &Plugin) -> Result<Self, OpError> {
        let (mut host, _) = Host::open(&plugin.path)?;
        let list = host.call(&json!({ "op": "list", "archive": archive }), Some(Duration::from_secs(120)), &mut || false, &mut super::ignore)?;
        let items = list
            .as_array()
            .into_iter()
            .flatten()
            .map(|v| Item {
                name: v["name"].as_str().unwrap_or("").replace('\\', "/").trim_start_matches('/').to_string(),
                is_dir: v["dir"].as_bool().unwrap_or(false),
                size: v["size"].as_u64().unwrap_or(0),
                modified: v["time"].as_i64().and_then(dos_ms),
                encrypted: false,
            })
            .collect();
        Ok(Self { host, items })
    }

    /// Each wanted entry is unpacked to a file of ours, handed on, and deleted.
    pub fn read(&mut self, archive: &Path, wanted: &[bool], each: Each) -> Result<(), OpError> {
        let temp = Temp::new().map_err(|e| OpError::io(archive, &e))?;
        let file = |i: u64| temp.0.join(i.to_string());
        let files: Vec<Value> = (0..self.items.len()).filter(|&i| wanted[i]).map(|i| json!([i, file(i as u64)])).collect();
        if files.is_empty() {
            return Ok(());
        }
        let mut stopped = false;
        let result = self.host.call(&json!({ "op": "unpack", "archive": archive, "files": files }), None, &mut || false, &mut |v| {
            let Some(i) = v["file"].as_u64() else { return Next::On };
            let path = file(i);
            let on = match (v["err"].as_str(), File::open(&path)) {
                (Some(e), _) => each(i as usize, Err(e.into())),
                (None, Ok(mut f)) => each(i as usize, Ok(&mut f)),
                (None, Err(e)) => each(i as usize, Err(e.to_string())),
            };
            let _ = fs::remove_file(path);
            if on {
                return Next::On;
            }
            stopped = true;
            Next::Stop
        });
        if stopped { Ok(()) } else { result.map(|_| ()) }
    }
}

/// Packs `names` (relative to the folder `from`, folders with `\` at the end) into a new archive.
pub fn create(plugin: &Plugin, dest: &Path, from: &Path, names: &[String], job: &mut Job) -> Result<bool, OpError> {
    let (mut host, _) = Host::open(&plugin.path)?;
    let before = job.summary.bytes;
    let mut bytes = 0;
    let cancel = job.cancel_flag();
    let result = host.call(
        &json!({ "op": "pack", "archive": dest, "from": from, "names": names }),
        None,
        &mut || cancel.load(Ordering::Relaxed),
        &mut |v| {
            bytes += v["progress"].as_u64().unwrap_or(0);
            job.summary.bytes = before + bytes;
            job.tick(dest);
            Next::On
        },
    );
    job.summary.bytes = before;
    if job.cancelled() {
        return Ok(false);
    }
    result.map(|_| true)
}
