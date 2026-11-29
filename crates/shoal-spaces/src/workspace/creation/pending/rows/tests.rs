use super::*;

/// Plans as their rows keep them, which take every part of their shape.
pub(super) fn samples() -> Vec<StoredPendingPlan> {
    let samples = serde_json::json!([
        {"source": {"base": "main", "files": "a".repeat(40)}, "git_profile": "work",
            "mode": "worker"},
        {"source": {"branch": {"name": "topic", "remote": "origin"}, "base": "main"}},
        {"source": {"branch": {"name": "topic", "remote": null}}},
        {"source": {"head": "b".repeat(40)}},
        {"source": {"workspace": "source"}, "git_profile": "work"},
        {"source": {}, "mode": "chat"},
        {"source": {"path": "/elsewhere/topic"}},
    ]);
    serde_json::from_value(samples).unwrap()
}

/// The plan `columns` keep, and the record's JSON.
fn read_back(columns: PlanColumns) -> Result<(Option<PendingWorktree>, Option<String>)> {
    let db = Connection::open_in_memory()?;
    Ok(db.query_row(
        "SELECT ?1 AS pending_plan, ?2 AS pending_source, ?3 AS pending_checkpoint",
        params![columns.plan, columns.source, columns.checkpoint],
        |row| Ok((plan(row)?, row.get("pending_plan")?)),
    )?)
}

#[test]
fn a_restore_s_kind_and_checkpoint_go_in_columns() -> Result<()> {
    let plan = PendingWorktree::restore(4.into());
    let columns = PlanColumns::of(Some(&plan));
    assert_eq!(columns.source, Some(SourceKind::Restore));
    assert_eq!(columns.checkpoint, Some(4.into()));
    let (read, record) = read_back(columns)?;
    assert_eq!(record.as_deref(), Some(r#"{"source":{}}"#));
    assert_eq!(read, Some(plan));
    Ok(())
}

#[test]
fn a_copy_of_live_files_names_no_checkpoint() -> Result<()> {
    let plan = PendingWorktree::copy("source".into(), None, Some("work"));
    let columns = PlanColumns::of(Some(&plan));
    assert_eq!(columns.checkpoint, None);
    assert_eq!(read_back(columns)?.0, Some(plan));
    Ok(())
}

#[test]
fn a_created_worktree_has_no_plan() -> Result<()> {
    assert_eq!(read_back(PlanColumns::of(None))?, (None, None));
    Ok(())
}
