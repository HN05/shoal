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
        shown(&db, &live.id)?.to_string(),
        Selector::from(live.number).to_string()
    );
    let removed = SpaceId::from("removed");
    assert_eq!(shown(&db, &removed)?.to_string(), "removed");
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
