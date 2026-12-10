use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_protocol::demos::Preset;

use super::StoredDemo;

shoal_store::stored_record! {
    /// What core's demos table keeps of a launch. No code reads it since
    /// the demos moved into records: core keeps the table, which the demos
    /// schema's migration reads, until the floor passes that migration.
    JournaledRecord(Journaled) in demos.record;
    samples = journaled();
}

/// A launch's fields that core's demos table keeps.
#[derive(Serialize, Deserialize, JsonSchema)]
struct Journaled {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    preset: Option<Preset>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    environment: BTreeMap<String, String>,
}

/// What core's demos table keeps, which takes every part of its shape.
fn journaled() -> Vec<Journaled> {
    let journaled = serde_json::json!([
        {"preset": "simulator", "environment": {"SHOAL_SIM_UDID": "UDID-1"}},
        {"preset": "web"},
        {"preset": "server"},
        {},
    ]);
    serde_json::from_value(journaled).unwrap()
}

/// Demos as their records keep them, which take every part of their shape.
pub(super) fn demos() -> Vec<StoredDemo> {
    let demos = serde_json::json!([
        {
            "execution_id": "run-0", "workspace_id": "work", "name": "demo-0",
            "started_at": 1, "id": "launch-0", "preset": "simulator",
            "viewer_command": ["serve-sim", "{udid}"],
            "environment": {"SHOAL_SIM_UDID": "UDID-1"},
            "host": "zmx", "group": "shoal", "place": "app", "data": {"socket": "/run/zmx"},
            "owned": true, "instance": "16435:1795721037",
            "nested": {"host": "herdr", "group": "shoal", "place": "pane-1",
                "data": {"socket": "/run/herdr"}, "owned": true, "instance": "1",
                "nested": {"host": "rex"}},
        },
        {
            "execution_id": "run-1", "workspace_id": "work", "name": "demo-1",
            "started_at": 1, "id": "launch-1", "preset": "web", "open": ["/"],
            "scheme": "https", "host": "rex",
        },
        {
            "execution_id": "run-2", "workspace_id": "work", "name": "demo-2",
            "started_at": 1, "id": "launch-2", "preset": "server", "scheme": "http",
            "host": "tmux",
        },
        {
            "execution_id": "run-3", "workspace_id": "work", "name": "demo-3",
            "started_at": 1, "id": "launch-3", "host": "zellij",
        },
        {
            "execution_id": "run-4", "workspace_id": "work", "name": "demo-4",
            "started_at": 1, "id": "launch-4", "host": "terminal",
        },
        {
            "execution_id": "run-5", "workspace_id": "work", "name": "demo-5",
            "has_run": true, "started_at": 1, "id": "launch-5", "host": "herdr",
        },
    ]);
    serde_json::from_value(demos).unwrap()
}

#[test]
fn a_demo_journals_its_start_and_its_stop_when_its_execution_ends() -> anyhow::Result<()> {
    use shoal_store::test_support::{migrated_with, seeds, write_with};
    let tested = crate::stand_in::TESTED;
    let mut db = migrated_with(tested)?;
    let tx = write_with(&mut db, tested)?;
    let repository = shoal_protocol::test_support::repository("repo", "/repo".as_ref());
    seeds::repository(&tx, &repository)?;
    let workspace = shoal_protocol::test_support::workspace("work", "repo", "work", "/w".as_ref());
    seeds::workspace(&tx, &workspace)?;
    let execution = shoal_protocol::test_support::execution("run", workspace.id.as_str());
    seeds::execution(&tx, &execution)?;
    super::record(
        &tx,
        &execution.id,
        &workspace.id,
        &crate::test_support::launch(None),
    )?;
    super::mark_run(&tx, &execution.id)?;
    tx.commit()?;
    let tx = write_with(&mut db, tested)?;
    shoal_store::test_support::seeds::ended_execution(&tx, &execution.id)?;
    tx.commit()?;
    let tx = write_with(&mut db, tested)?;
    assert!(!super::runs_demo(&tx.state(), &execution.id));
    let kinds = shoal_store::test_support::journal::kinds(&tx, &workspace.id)?;
    let demo_kinds: Vec<_> = kinds
        .iter()
        .filter(|kind| kind.starts_with("demo_"))
        .collect();
    assert_eq!(demo_kinds, ["demo_started", "demo_stopped"]);
    Ok(())
}
