use super::StoredDemo;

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
    tx.execute("DELETE FROM executions", [])?;
    tx.commit()?;
    let tx = write_with(&mut db, tested)?;
    assert!(!super::runs_demo(&tx.state(), &execution.id));
    let mut statement = tx.prepare("SELECT kind FROM space_events ORDER BY id")?;
    let kinds: Vec<String> =
        (statement.query_map([], |row| row.get(0))?).collect::<rusqlite::Result<_>>()?;
    let demo_kinds: Vec<_> = kinds
        .iter()
        .filter(|kind| kind.starts_with("demo_"))
        .collect();
    assert_eq!(demo_kinds, ["demo_started", "demo_stopped"]);
    Ok(())
}
