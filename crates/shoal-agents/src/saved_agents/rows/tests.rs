use crate::execution::recovery::{SavedFile, SavedKind};
use anyhow::Result;
use shoal_ids::space_ids::SpaceId;

use super::*;
use shoal_store::test_support::{migrated_with, seeds, write};

fn saved(execution: &str, kind: SavedKind) -> SavedFile {
    SavedFile {
        execution: execution.into(),
        kind,
        agent: Some("claude".into()),
        stopped_at: Some(shoal_protocol::time::UnixTime::from_seconds(1_700_000_000)),
    }
}

pub(super) fn samples() -> Vec<SavedDetails> {
    let samples = serde_json::json!([
        {"agent": "claude", "stopped_at": 1_700_000_000},
        {},
    ]);
    serde_json::from_value(samples).unwrap()
}

#[test]
fn a_space_lists_its_stopped_agents_before_its_last_sessions() -> Result<()> {
    let mut db = migrated_with(crate::migrations::TESTED)?;
    let tx = write(&mut db)?;
    let (space, other) = (SpaceId::from("space"), SpaceId::from("other"));
    seeds::bare_space(&tx, &space)?;
    seeds::bare_space(&tx, &other)?;
    let files = [
        saved("b", SavedKind::LastSession),
        saved("c", SavedKind::Stopped),
        saved("a", SavedKind::LastSession),
        saved("d", SavedKind::Stopped),
    ];
    let _ = replace(&tx, &space, &files)?;
    let _ = replace(&tx, &other, &[saved("e", SavedKind::Stopped)])?;

    let listed = of_space(&tx, &space)?;
    let order: Vec<_> = listed.iter().map(|file| file.execution.as_str()).collect();
    assert_eq!(order, ["c", "d", "a", "b"]);
    assert_eq!(listed[0], files[1]);
    assert_eq!(by_space(&tx)?.get(&space), Some(&listed));
    assert_eq!(by_space(&tx)?.get(&other).map(Vec::len), Some(1));
    Ok(())
}

#[test]
fn a_removed_space_takes_its_saved_agents_with_it() -> Result<()> {
    let mut db = migrated_with(crate::migrations::TESTED)?;
    let tx = write(&mut db)?;
    let space = SpaceId::from("space");
    seeds::bare_space(&tx, &space)?;
    let _ = replace(&tx, &space, &[saved("a", SavedKind::Stopped)])?;

    tx.execute("DELETE FROM spaces WHERE id=?1", [&space])?;

    assert!(by_space(&tx)?.is_empty());
    Ok(())
}
