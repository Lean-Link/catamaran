//! Tauri commands over `catamaran_core::plan`: a plan an AI client proposed is checked for the
//! plan pane and, on the user's Enter there, applied as one journal entry.
//!
//! `plan_apply` is reached only from the window's own script (the plan pane's Enter). The
//! control channel has no request that leads here, so no MCP tool can apply a plan.

use crate::file_ops::{emitter, extra, run_exclusive, ErrorKind, OpError};
use catamaran_core::journal::Kind;
use catamaran_core::plan::{self, Applied, Checked, Plan, Problem};
use serde::Serialize;
use tauri::AppHandle;

/// The plan as it stands against the disk now: its problems and the resulting tree.
#[tauri::command]
pub async fn plan_check(plan: Plan, skip: Vec<usize>, roots: Vec<String>) -> Result<Checked, OpError> {
    tauri::async_runtime::spawn_blocking(move || plan::check(&plan, &skip, &roots)).await.map_err(|e| OpError::new(ErrorKind::Other, e.to_string()))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanReport {
    /// Not empty: the plan no longer passes its check, and nothing ran.
    problems: Vec<Problem>,
    applied: Option<Applied>,
    /// The journal entry to undo it by.
    journal_entry: Option<u64>,
}

/// Runs the ticked steps of `plan` as one operation and one journal entry (who: the client).
#[tauri::command]
pub async fn plan_apply(app: AppHandle, plan: Plan, skip: Vec<usize>, roots: Vec<String>, client: String) -> Result<PlanReport, OpError> {
    run_exclusive(app, move |app, state| {
        let mut report = emitter(app);
        let mut recorder = crate::journal::recorder(app);
        let place = plan::check(&plan, &skip, &roots).base;
        let done = plan::apply(&plan, &skip, &roots, &state.cancel, &mut report, &|| extra(app), &mut recorder);
        let name: String = client.trim().chars().take(80).collect();
        let who = if name.is_empty() { "mcp".to_string() } else { format!("mcp: {name}") };
        let items = (plan.ops.len() - skip.len().min(plan.ops.len())) as u64;
        let journal_entry = crate::journal::add_as(app, &who, Kind::Plan, plan.title.trim().to_string(), &place, items, recorder);
        Ok(match done {
            Ok(applied) => PlanReport { problems: Vec::new(), applied: Some(applied), journal_entry },
            Err(problems) => PlanReport { problems, applied: None, journal_entry },
        })
    })
    .await
}
