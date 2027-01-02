use anyhow::Result;
use shoal_store::test_support::{migrated_with, seeds, write};

use super::*;

#[test]
fn a_space_lists_the_newest_sessions_its_restarts_cleared() -> Result<()> {
    let mut db = migrated_with(crate::migrations::TESTED)?;
    let tx = write(&mut db)?;
    let (space, other) = (SpaceId::from("space"), SpaceId::from("other"));
    seeds::bare_space(&tx, &space)?;
    seeds::bare_space(&tx, &other)?;
    let cleared = |space: &SpaceId, number: usize| {
        let execution = ExecutionId::from(format!("{space}-{number}"));
        let session = AgentSessionId::from(format!("session-{number}"));
        record(&tx, (space, &execution), &Agent::from("claude"), session);
    };
    cleared(&other, 0);
    for number in 0..KEPT + 2 {
        cleared(&space, number);
    }

    let listed = of_space(&tx.state(), &space);
    assert_eq!(listed.len(), KEPT);
    assert_eq!(listed[0].session.as_str(), format!("session-{}", KEPT + 1));
    assert_eq!(listed[KEPT - 1].session.as_str(), "session-2");
    assert!(listed.iter().all(|session| !session.current));
    assert_eq!(of_space(&tx.state(), &other).len(), 1);
    Ok(())
}
