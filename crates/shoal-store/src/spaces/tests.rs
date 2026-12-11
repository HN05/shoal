use anyhow::Result;
use shoal_selectors::Selector;

use super::*;
use crate::test_support::{migrated, seeds, write};

#[test]
fn a_space_shows_as_its_number_and_a_removed_one_as_its_id() -> Result<()> {
    let mut db = migrated()?;
    let db = crate::test_support::write(&mut db)?;
    let live = seeds::ready_workspace(&db, "repo", "topic", "topic")?;
    assert_eq!(
        shown(&db.read(), &live.id)?.to_string(),
        Selector::from(live.number).to_string()
    );
    let removed = SpaceId::from("removed");
    assert_eq!(shown(&db.read(), &removed)?.to_string(), "removed");
    Ok(())
}

#[test]
fn a_new_space_skips_the_number_a_removed_space_s_proposal_keeps() -> Result<()> {
    let mut db = migrated()?;
    let db = write(&mut db)?;
    let live = seeds::ready_workspace(&db, "repo", "topic", "topic")?;
    let proposer = SpaceNumber::new(live.number.get() + 1);
    seeds::number_hold(&db, "proposal", "repo", proposer)?;
    assert_eq!(free_number(&db)?, SpaceNumber::new(proposer.get() + 1));
    Ok(())
}

#[test]
fn a_repository_s_spaces_are_read_through_their_index() -> Result<()> {
    let db = crate::test_support::queries::populated_database()?;
    crate::test_support::queries::check_query_growth(
        &db,
        &repository_facts_query(),
        "s",
        "repository_id",
        "owner-0",
    )
}

/// The workspaces `names`, each building on the next one's base as
/// `bases` pairs them.
fn stacked(names: &[&str], bases: &[(&str, &str)]) -> Result<Connection> {
    let mut db = migrated()?;
    crate::test_support::seeded(&mut db, |tx| {
        for name in names {
            seeds::ready_workspace(tx, "repo", name, name)?;
        }
        for (stacked, base) in bases {
            tx.execute(
                "UPDATE workspaces SET base_workspace_id=?2 WHERE id=?1",
                [stacked, base],
            )?;
        }
        Ok(())
    })?;
    Ok(db)
}

fn builds(db: &Connection, workspace: &str, on: &str) -> Result<bool> {
    let read = crate::test_support::read_with(db, &[])?;
    builds_on(&read, &SpaceId::from(workspace), &SpaceId::from(on))
}

#[test]
fn a_workspace_builds_on_itself_and_each_base_above_it() -> Result<()> {
    let db = stacked(
        &["top", "middle", "bottom"],
        &[("bottom", "middle"), ("middle", "top")],
    )?;
    assert!(builds(&db, "bottom", "bottom")?);
    assert!(builds(&db, "bottom", "middle")?);
    assert!(builds(&db, "bottom", "top")?);
    assert!(!builds(&db, "top", "bottom")?);
    Ok(())
}

#[test]
fn a_workspace_builds_on_no_other_line() -> Result<()> {
    let db = stacked(&["left", "right", "base"], &[("left", "base")])?;
    assert!(!builds(&db, "left", "right")?);
    assert!(!builds(&db, "right", "base")?);
    Ok(())
}

#[test]
fn a_line_of_bases_that_leads_back_into_itself_ends() -> Result<()> {
    let db = stacked(
        &["first", "second", "other"],
        &[("first", "second"), ("second", "first")],
    )?;
    assert!(builds(&db, "first", "second")?);
    assert!(!builds(&db, "first", "other")?);
    Ok(())
}
