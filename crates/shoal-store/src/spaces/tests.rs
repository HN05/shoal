use anyhow::Result;
use shoal_selectors::Selector;

use super::*;
use crate::test_support::{migrated, seeds, write};

#[test]
fn a_done_space_is_done_and_its_neighbour_unfinished() -> Result<()> {
    let mut db = migrated()?;
    let done = seeds::ready_workspace(&db, "repo", "topic", "topic")?;
    let open = seeds::ready_workspace(&db, "repo", "other", "other")?;
    seeds::done(&db, &done.id)?;
    let tx = write(&mut db)?;
    assert_eq!(work(&tx, &done.id)?, Work::Done);
    assert_eq!(work(&tx, &open.id)?, Work::Unfinished);
    Ok(())
}

#[test]
fn a_space_shows_as_its_number_and_a_removed_one_as_its_id() -> Result<()> {
    let db = migrated()?;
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
    let db = migrated()?;
    let live = seeds::ready_workspace(&db, "repo", "topic", "topic")?;
    let proposer = SpaceNumber::new(live.number.get() + 1);
    seeds::number_hold(&db, "proposal", "repo", proposer)?;
    assert_eq!(free_number(&db)?, SpaceNumber::new(proposer.get() + 1));
    Ok(())
}
