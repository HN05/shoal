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

/// Plans as their records keep them, one for each sample.
pub(super) fn rows() -> Vec<PlanRow> {
    (samples().into_iter().enumerate())
        .map(|(n, plan)| PlanRow {
            worktree_id: WorktreeId::from(format!("workspace-{n}")),
            plan,
        })
        .collect()
}

/// The plan the record of `plan` keeps, and the record's JSON.
fn read_back(plan: &PendingWorktree) -> Result<(PendingWorktree, String)> {
    let stored = StoredPendingPlan::of(plan);
    Ok((stored.worktree()?, serde_json::to_string(&stored)?))
}

#[test]
fn a_restore_s_record_names_its_kind_and_checkpoint() -> Result<()> {
    let plan = PendingWorktree::restore(4.into());
    let (read, record) = read_back(&plan)?;
    assert_eq!(record, r#"{"source":{"kind":"restore","checkpoint":4}}"#);
    assert_eq!(read, plan);
    Ok(())
}

#[test]
fn a_copy_of_live_files_names_no_checkpoint() -> Result<()> {
    let plan = PendingWorktree::copy("source".into(), None, Some("work"));
    let (read, record) = read_back(&plan)?;
    assert!(!record.contains("checkpoint"), "{record}");
    assert_eq!(read, plan);
    Ok(())
}

#[test]
fn a_workspace_keeps_its_plan_until_its_worktree_is_created() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let tx = shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED)?;
    let id = shoal_store::test_support::seeds::ready_workspace(&tx, "repo", "work", "fix")?.id;
    let plan = PendingWorktree::restore(4.into());
    let worktree = shoal_store::spaces::worktree_of(&tx.state(), &id).unwrap();
    put(&tx, &worktree, &plan);
    assert_eq!(read(&tx.state(), &id)?, Some(plan));
    forget(&tx, &worktree);
    assert_eq!(read(&tx.state(), &id)?, None);
    Ok(())
}
