use super::*;

/// Plans as their rows keep them, which take every part of their shape.
pub(super) fn samples() -> Vec<StoredPendingPlan> {
    let samples = serde_json::json!([
        {"source": {"kind": "new", "base": "main", "files": "a".repeat(40)},
            "git_profile": "work", "mode": "worker"},
        {"source": {"kind": "existing", "branch": {"name": "topic", "remote": "origin"},
            "base": "main"}},
        {"source": {"kind": "existing", "branch": {"name": "topic", "remote": null}}},
        {"source": {"kind": "commit", "head": "b".repeat(40)}},
        {"source": {"kind": "copy", "workspace": "source", "checkpoint": 3},
            "git_profile": "work"},
        {"source": {"kind": "restore", "checkpoint": 2}, "mode": "chat"},
        {"source": {"kind": "outside", "path": "/elsewhere/topic"}},
        {"source": {"kind": "new", "workspace": "base-space"}},
        {"source": {"kind": "existing", "branch": {"name": "topic", "remote": null},
            "workspace": "base-space"}},
    ]);
    serde_json::from_value(samples).unwrap()
}

/// The plan the column value `column` keeps, and the record's JSON.
fn read_back(
    column: Option<Json<PendingPlanRecord>>,
) -> Result<(Option<PendingWorktree>, Option<String>)> {
    let db = rusqlite::Connection::open_in_memory()?;
    Ok(db.query_row("SELECT ?1 AS pending_plan", [column], |row| {
        Ok((plan(row)?, row.get("pending_plan")?))
    })?)
}

#[test]
fn a_restore_s_record_names_its_kind_and_checkpoint() -> Result<()> {
    let plan = PendingWorktree::restore(4.into());
    let (read, record) = read_back(plan_column(Some(&plan)))?;
    assert_eq!(
        record.as_deref(),
        Some(r#"{"source":{"kind":"restore","checkpoint":4}}"#)
    );
    assert_eq!(read, Some(plan));
    Ok(())
}

#[test]
fn a_copy_of_live_files_names_no_checkpoint() -> Result<()> {
    let plan = PendingWorktree::copy("source".into(), None, Some("work"));
    let (read, record) = read_back(plan_column(Some(&plan)))?;
    let record = record.unwrap_or_default();
    assert!(!record.contains("checkpoint"), "{record}");
    assert_eq!(read, Some(plan));
    Ok(())
}

#[test]
fn a_created_worktree_has_no_plan() -> Result<()> {
    assert_eq!(read_back(plan_column(None))?, (None, None));
    Ok(())
}
