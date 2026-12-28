//! A launch queued in 0.28.13 can wait for a preparation that omitted
//! the step whose end releases it. The setup blocker identifies the wait
//! even when the preparation itself records no launch.
use std::collections::HashSet;

use anyhow::{Context as _, Result};
use serde_json::Value;
use shoal_store::{Key, operation_kinds, schema::Sources};

fn awaited(sources: &Sources<'_>) -> Result<HashSet<String>> {
    let blockers = sources.records("agent_queue_blockers")?;
    Ok(blockers
        .iter()
        .filter(|blocker| blocker["kind"] == "setup")
        .filter_map(|blocker| blocker["target"].as_str().map(str::to_owned))
        .collect())
}

fn missing(steps: &Value) -> bool {
    steps["setup"] == true && steps["post_setup"] == false
}

pub(super) fn waiting(sources: &Sources<'_>) -> Result<Vec<(Key, Value)>> {
    let awaited = awaited(sources)?;
    let mut changed = Vec::new();
    for mut plan in sources.records("waiting_preparations")? {
        if plan["for_agent"] == true
            && missing(&plan["steps"])
            && let Some(id) = plan["workspace_id"]
                .as_str()
                .filter(|id| awaited.contains(*id))
        {
            let key = Key::new(id);
            plan["steps"]["post_setup"] = Value::Bool(true);
            changed.push((key, plan));
        }
    }
    Ok(changed)
}

pub(super) fn interrupted(sources: &Sources<'_>) -> Result<Vec<(Key, Value)>> {
    let awaited = awaited(sources)?;
    let mut changed = Vec::new();
    for mut operation in sources.records("space_operations")? {
        if operation["kind"] == "preparation"
            && operation["record"]["worktree"].is_null()
            && missing(&operation["record"]["steps"])
            && operation["subject"]
                .as_str()
                .is_some_and(|id| awaited.contains(id))
        {
            let id = operation["id"]
                .as_i64()
                .context("a preparation has no operation ID")?;
            operation["record"]["steps"]["post_setup"] = Value::Bool(true);
            changed.push((operation_kinds::key(id.into()), operation));
        }
    }
    Ok(changed)
}
