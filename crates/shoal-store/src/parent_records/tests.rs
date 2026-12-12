use super::*;

/// Links as their records keep them: to a parent here, and to parents
/// elsewhere in each shape the hub lists them.
pub(super) fn links() -> Vec<ParentLink> {
    serde_json::from_value(serde_json::json!([
        {"space_id": SpaceId::SYSTEM, "parent_id": SpaceId::ROOT},
        {"space_id": "space-4", "parent_id": SpaceId::ROOT},
        {"space_id": "space-0", "parent_id": "parent"},
        {"space_id": "space-1", "parent_id": "away", "elsewhere": {"name": "Plan the release"}},
        {"space_id": "space-2", "parent_id": "away",
            "elsewhere": {"name": "Fix login", "worktree": {"branch": "fix-login"}}},
        {"space_id": "space-3", "parent_id": "away",
            "elsewhere": {"name": "Review a commit", "worktree": {}}},
    ]))
    .unwrap()
}

#[test]
fn a_space_without_a_link_cannot_commit() -> anyhow::Result<()> {
    use crate::test_support::{migrated, seeded, seeds, write};
    let mut db = migrated()?;
    let space = SpaceId::from("work");
    let key = Key::new(space.as_str());
    let tx = write(&mut db)?;
    seeds::bare_space(&tx, &space)?;
    tx.remove(&ParentWriter::new(), &key);
    let error = tx.commit().unwrap_err().to_string();
    assert!(error.contains("space_parents"), "{error}");

    seeded(&mut db, |tx| seeds::bare_space(tx, &space))?;
    let tx = write(&mut db)?;
    tx.remove(&ParentWriter::new(), &key);
    let error = tx.commit().unwrap_err().to_string();
    assert!(error.contains("cannot go"), "{error}");
    Ok(())
}
