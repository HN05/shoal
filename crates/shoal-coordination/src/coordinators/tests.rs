use anyhow::Result;
use rusqlite::Connection;
use shoal_store::Read;
use shoal_store::test_support::{migrated, seeds};

use super::*;

/// A read of `db`'s tables and records.
fn read(db: &Connection) -> Read<'_> {
    shoal_store::test_support::read_with(db, &[]).unwrap()
}

/// The spaces `top`, `middle` below it and `child` below that.
fn line(db: &mut Connection) -> Result<[SpaceId; 3]> {
    let line = ["top", "middle", "child"].map(SpaceId::from);
    shoal_store::test_support::seeded(db, |tx| {
        for space in &line {
            seeds::bare_space(tx, space)?;
        }
        seeds::parent(tx, &line[1], &line[0])?;
        seeds::parent(tx, &line[2], &line[1])
    })?;
    Ok(line)
}

#[test]
fn the_parties_above_end_at_space_0_after_those_elsewhere() -> Result<()> {
    let mut db = migrated()?;
    let [top, _, child] = line(&mut db)?;
    let agents = TrackedAgents::of(&[top.clone(), child.clone()]);
    let far = SpaceId::from("far");
    let parties = parties_above(&read(&db), &child, &agents, vec![far.clone()])?;
    assert_eq!(parties, [top.clone(), far, SpaceId::root()]);
    // A space with an agent of its own asks the nearest party above.
    assert_eq!(
        deciders(&read(&db), &child, &agents, Vec::new())?,
        [top, SpaceId::root()]
    );
    Ok(())
}

#[test]
fn the_parties_above_its_coordinator_decide_for_a_space_without_an_agent() -> Result<()> {
    let mut db = migrated()?;
    let [top, middle, child] = line(&mut db)?;
    let agents = TrackedAgents::of(&[top.clone(), middle]);
    assert_eq!(
        deciders(&read(&db), &child, &agents, Vec::new())?,
        [top.clone(), SpaceId::root()]
    );
    // The user acts in a top-level space without one, and decides for it.
    assert_eq!(
        deciders(&read(&db), &top, &TrackedAgents::default(), Vec::new())?,
        [SpaceId::root()]
    );
    Ok(())
}

#[test]
fn the_parties_from_a_space_count_it_while_it_has_an_agent() -> Result<()> {
    let mut db = migrated()?;
    let [top, middle, _] = line(&mut db)?;
    let agents = TrackedAgents::of(&[top.clone(), middle.clone()]);
    assert_eq!(
        parties_from(&read(&db), &middle, &agents, Vec::new())?,
        [middle.clone(), top.clone(), SpaceId::root()]
    );
    let agents = TrackedAgents::of(std::slice::from_ref(&top));
    assert_eq!(
        parties_from(&read(&db), &middle, &agents, Vec::new())?,
        [top, SpaceId::root()]
    );
    assert_eq!(
        parties_from(&read(&db), &SpaceId::root(), &agents, Vec::new())?,
        [SpaceId::root()]
    );
    Ok(())
}
