use anyhow::Result;

use super::*;
use crate::test_support::{migrated, seeds};

/// A read of `db`'s tables and records.
fn read(db: &Connection) -> Read<'_> {
    crate::test_support::read_with(db, &[]).unwrap()
}

/// The spaces `child` below `parent`, which is below space 0.
fn child_below_parent(db: &Connection) -> Result<(SpaceId, SpaceId)> {
    let (parent, child) = (SpaceId::from("parent"), SpaceId::from("child"));
    seeds::bare_space(db, &parent)?;
    seeds::bare_space(db, &child)?;
    seeds::parent(db, &child, &parent)?;
    Ok((parent, child))
}

#[test]
fn what_a_space_sends_up_reaches_the_nearest_agent_or_else_space_0() -> Result<()> {
    let db = migrated()?;
    let (parent, child) = child_below_parent(&db)?;
    let none = TrackedAgents::default();
    assert_eq!(
        receiver_above(&read(&db), &child, &none)?,
        Receiver::Here(SpaceId::root())
    );
    let running = TrackedAgents::of(std::slice::from_ref(&parent));
    assert_eq!(
        receiver_above(&read(&db), &child, &running)?,
        Receiver::Here(parent.clone())
    );
    // From the space itself, its own agent comes first.
    assert_eq!(
        receiver_from(&read(&db), &parent, &running)?,
        Receiver::Here(parent)
    );
    Ok(())
}

#[test]
fn an_agent_reporting_its_turn_state_receives_what_a_space_sends_up() -> Result<()> {
    let mut db = migrated()?;
    let (parent, child) = child_below_parent(&db)?;
    let tx = crate::test_support::write_with(&mut db, &[])?;
    let reported = crate::agent_states::StoredAgentState {
        space_id: parent.clone(),
        state: shoal_protocol::state::AgentState::Idle,
        execution_id: None,
    };
    tx.put(&crate::agent_states::AgentStateWriter::new(), reported);
    let none = TrackedAgents::default();
    assert_eq!(
        receiver_above(&tx.read(), &child, &none)?,
        Receiver::Here(parent)
    );
    Ok(())
}

#[test]
fn the_walk_up_stops_at_the_first_space_another_machine_runs() -> Result<()> {
    let db = migrated()?;
    let (parent, child) = child_below_parent(&db)?;
    let elsewhere = SpaceId::from("elsewhere");
    seeds::parent(&db, &parent, &elsewhere)?;
    let none = TrackedAgents::default();
    assert_eq!(
        receiver_above(&read(&db), &child, &none)?,
        Receiver::Elsewhere(elsewhere)
    );
    Ok(())
}

#[test]
fn a_space_this_machine_no_longer_has_reaches_space_0() -> Result<()> {
    let db = migrated()?;
    let (gone, none) = (SpaceId::from("gone"), TrackedAgents::default());
    assert_eq!(
        receiver_above(&read(&db), &gone, &none)?,
        Receiver::Here(SpaceId::root())
    );
    assert_eq!(
        receiver_from(&read(&db), &gone, &none)?,
        Receiver::Here(SpaceId::root())
    );
    Ok(())
}

#[test]
fn each_space_s_ancestors_come_nearest_first() -> Result<()> {
    let db = migrated()?;
    let (parent, child) = child_below_parent(&db)?;
    let grandchild = SpaceId::from("grandchild");
    seeds::bare_space(&db, &grandchild)?;
    seeds::parent(&db, &grandchild, &child)?;
    let ancestors = ancestors_among(&db, &Among::new([&grandchild, &child, &parent]))?;
    let ids = |space: &SpaceId| -> Vec<SpaceId> {
        (ancestors.get(space).into_iter().flatten())
            .map(|ancestor| ancestor.id.clone())
            .collect()
    };
    assert_eq!(ids(&grandchild), [child.clone(), parent.clone()]);
    assert_eq!(ids(&child), std::slice::from_ref(&parent));
    assert_eq!(ids(&parent), Vec::<SpaceId>::new());
    Ok(())
}
