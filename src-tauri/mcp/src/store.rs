//! Where the settings come from and go to: the running window when Catamaran is open (changes
//! apply at once, with an Undo note in the window), else settings.toml in its config folder
//! (changes apply at the next start), checked against the options-schema.json the window wrote.

use crate::link::Link;
use crate::model::{set_path, Schema};
use catamaran_core::control::{ControlError, SCHEMA_FILE};
use catamaran_core::settings::{read_settings, write_settings};
use serde_json::{json, Map, Value};
use std::path::PathBuf;

pub struct Store {
    pub link: Link,
    config_dir: Option<PathBuf>,
}

/// The schema and settings to work on, and whether they are the running window's.
pub struct Snapshot {
    pub schema: Schema,
    pub state: Map<String, Value>,
    pub live: bool,
}

impl Store {
    pub fn new(link: Link, config_dir: Option<PathBuf>) -> Self {
        Self { link, config_dir }
    }

    pub async fn snapshot(&self) -> Result<Snapshot, ControlError> {
        match self.link.call("snapshot", Value::Null).await {
            Ok(v) => {
                let schema = serde_json::from_value(v.get("schema").cloned().unwrap_or_default())
                    .map_err(|e| ControlError::new("failed", format!("The window sent a schema this server can't read: {e}")))?;
                let state = v.get("state").and_then(Value::as_object).cloned().unwrap_or_default();
                Ok(Snapshot { schema, state, live: true })
            }
            Err(e) if e.kind == "not_running" => self.closed_snapshot(),
            Err(e) => Err(e),
        }
    }

    /// Catamaran's config folder (settings.toml, the journal), when it is known.
    pub fn config_dir(&self) -> Option<&PathBuf> {
        self.config_dir.as_ref()
    }

    fn dir(&self) -> Result<&PathBuf, ControlError> {
        self.config_dir
            .as_ref()
            .ok_or_else(|| ControlError::new("not_running", "Catamaran isn't running and its config folder is unknown"))
    }

    fn closed_snapshot(&self) -> Result<Snapshot, ControlError> {
        let dir = self.dir()?;
        let text = std::fs::read_to_string(dir.join(SCHEMA_FILE)).map_err(|_| {
            ControlError::new(
                "not_running",
                "Catamaran isn't running, and it hasn't been started on this PC yet (no options-schema.json in its config folder). Start it with app_open.",
            )
        })?;
        let schema: Schema = serde_json::from_str(&text)
            .map_err(|e| ControlError::new("failed", format!("{}: {e}", dir.join(SCHEMA_FILE).display())))?;
        let state = read_settings(dir).map_err(|e| ControlError::new("failed", e))?;
        if state.get("automation").and_then(|a| a.get("allow")).and_then(Value::as_str) == Some("never") {
            return Err(ControlError::new(
                "not_allowed",
                "Catamaran's user switched AI control off (Configuration > Options > Misc > AI control)",
            ));
        }
        Ok(Snapshot { schema, state, live: false })
    }

    /// Writes `set` (settings path → value; already checked) and says where it went. `summary`
    /// is the line the window shows with its Undo button.
    pub async fn apply(&self, live: bool, set: Map<String, Value>, summary: String) -> Result<Value, ControlError> {
        if live {
            let answer = self.link.call("apply", json!({ "set": set, "summary": summary })).await?;
            return Ok(json!({ "applied": true, "where": "the running Catamaran window (it shows an Undo note)", "window": answer }));
        }
        let dir = self.dir()?;
        let mut settings = read_settings(dir).map_err(|e| ControlError::new("failed", e))?;
        for (path, value) in set {
            set_path(&mut settings, &path, value);
        }
        write_settings(dir, &Value::Object(settings)).map_err(|e| ControlError::new("failed", e))?;
        Ok(json!({
            "applied": true,
            "where": format!("{} (Catamaran isn't running; the change applies when it next starts)", dir.join("settings.toml").display()),
        }))
    }
}
