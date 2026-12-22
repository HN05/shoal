use anyhow::Result;

use super::*;
use crate::test_support::{migrated, seeded, seeds};

/// A read of `db`'s tables and records.
fn read(db: &Connection) -> Read<'_> {
    crate::test_support::read_with(db, &[]).unwrap()
}

/// The spaces `child` below `parent`, which is top-level.
fn child_below_parent(db: &mut Connection) -> Result<(SpaceId, SpaceId)> {
    let (parent, child) = (SpaceId::from("parent"), SpaceId::from("child"));
    seeded(db, |tx| {
        seeds::bare_space(tx, &parent)?;
        seeds::bare_space(tx, &child)?;
        seeds::parent(tx, &child, &parent)
    })?;
    Ok((parent, child))
}

#[test]
fn what_a_space_sends_up_reaches_the_nearest_agent_or_else_space_0() -> Result<()> {
    let mut db = migrated()?;
    let (parent, child) = child_below_parent(&mut db)?;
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
    let (parent, child) = child_below_parent(&mut db)?;
    let tx = crate::test_support::write_with(&mut db, &[])?;
    seeds::agent_state(&tx, &parent, shoal_protocol::state::AgentState::Idle);
    let none = TrackedAgents::default();
    assert_eq!(
        receiver_above(&tx.read(), &child, &none)?,
        Receiver::Here(parent)
    );
    Ok(())
}

#[test]
fn the_walk_up_stops_at_the_first_space_another_machine_runs() -> Result<()> {
    let mut db = migrated()?;
    let (parent, child) = child_below_parent(&mut db)?;
    let elsewhere = SpaceId::from("elsewhere");
    seeded(&mut db, |tx| seeds::parent(tx, &parent, &elsewhere))?;
    let none = TrackedAgents::default();
    assert_eq!(
        receiver_above(&read(&db), &child, &none)?,
        Receiver::Elsewhere(elsewhere)
    );
    Ok(())
}

#[test]
fn an_event_past_the_acting_party_goes_to_the_next_one_here_or_stays_past_elsewhere() -> Result<()>
{
    let mut db = migrated()?;
    let (parent, child) = child_below_parent(&mut db)?;
    let running = TrackedAgents::of(std::slice::from_ref(&parent));
    let nearest = receiver_from(&read(&db), &child, &running)?;
    assert_eq!(
        past_acting(&read(&db), nearest, &running, true)?,
        (Receiver::Here(SpaceId::root()), false)
    );
    let elsewhere = SpaceId::from("elsewhere");
    seeded(&mut db, |tx| seeds::parent(tx, &parent, &elsewhere))?;
    let nearest = receiver_above(&read(&db), &parent, &running)?;
    assert_eq!(
        past_acting(&read(&db), nearest, &running, true)?,
        (Receiver::Elsewhere(elsewhere), true)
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
    let mut db = migrated()?;
    let (parent, child) = child_below_parent(&mut db)?;
    let grandchild = SpaceId::from("grandchild");
    seeded(&mut db, |tx| {
        seeds::bare_space(tx, &grandchild)?;
        seeds::parent(tx, &grandchild, &child)
    })?;
    let read = read(&db);
    let among = [grandchild.clone(), child.clone(), parent.clone()];
    let ancestors = ancestors_among(read.state(), &among);
    let ids = |space: &SpaceId| -> Vec<SpaceId> {
        (ancestors.get(space).into_iter().flatten())
            .map(|ancestor| ancestor.id.clone())
            .collect()
    };
    assert_eq!(
        ids(&grandchild),
        [child.clone(), parent.clone(), SpaceId::root()]
    );
    assert_eq!(ids(&child), [parent.clone(), SpaceId::root()]);
    assert_eq!(ids(&parent), [SpaceId::root()]);
    Ok(())
}

#[test]
fn the_walk_down_from_space_0_takes_every_space_below_it() -> Result<()> {
    let mut db = migrated()?;
    let (parent, child) = child_below_parent(&mut db)?;
    let read = read(&db);
    let below = subtree(read.state(), &SpaceId::root());
    assert_eq!(below[0], SpaceId::root());
    for space in [SpaceId::system(), parent.clone(), child.clone()] {
        assert!(below.contains(&space), "{space} in {below:?}");
    }
    let top_level = children(read.state(), &SpaceId::root());
    assert!(!top_level.contains(&child), "{top_level:?}");
    Ok(())
}

mod walks {
    use std::collections::{HashMap, HashSet};

    use proptest::prelude::*;
    use shoal_ids::space_ids::SpaceId;

    use super::super::{line_above, paths_below};

    /// Links among eight spaces, each child below one parent, cycles and
    /// spaces linked to themselves among them.
    fn links() -> impl Strategy<Value = HashMap<SpaceId, SpaceId>> {
        prop::collection::vec((0..8u8, 0..8u8), 0..12).prop_map(|pairs| {
            (pairs.into_iter())
                .map(|(child, parent)| (space(child), space(parent)))
                .collect()
        })
    }

    fn space(index: u8) -> SpaceId {
        SpaceId::from(format!("s{index}"))
    }

    fn children_of(links: &HashMap<SpaceId, SpaceId>) -> impl Fn(&SpaceId) -> Vec<SpaceId> + '_ {
        |at| {
            (links.iter())
                .filter(|(_, parent)| *parent == at)
                .map(|(child, _)| child.clone())
                .collect()
        }
    }

    proptest! {
        #![proptest_config(shoal_core::test_support::properties::config())]

        /// The walk up follows each link once, never back to its start.
        #[test]
        fn the_line_above_follows_each_link_once(links in links(), start in 0..8u8) {
            let id = space(start);
            let line = line_above(&id, |at| links.get(at).cloned());
            let mut at = &id;
            for parent in &line {
                prop_assert_eq!(links.get(at), Some(parent));
                at = parent;
            }
            prop_assert!(!line.contains(&id));
            let unique: HashSet<&SpaceId> = line.iter().collect();
            prop_assert_eq!(unique.len(), line.len());
            // It ends where the next link leads nowhere new.
            if let Some(next) = links.get(at) {
                prop_assert!(next == &id || line.contains(next));
            }
        }

        /// The walk down reaches each space whose line runs through the
        /// start once, nearest first and by ID within a depth, each path a
        /// chain of links from the start.
        #[test]
        fn the_paths_below_reach_each_space_whose_line_runs_through_the_start(
            links in links(),
            start in 0..8u8,
        ) {
            let id = space(start);
            let paths = paths_below(&id, children_of(&links), |_| true);
            prop_assert_eq!(&paths[0], &vec![id.clone()]);
            for path in &paths[1..] {
                for pair in path.windows(2) {
                    prop_assert_eq!(links.get(&pair[1]), Some(&pair[0]));
                }
            }
            let order: Vec<(usize, &SpaceId)> =
                paths.iter().map(|path| (path.len(), path.last().unwrap())).collect();
            prop_assert!(order.windows(2).all(|pair| pair[0] <= pair[1]), "{order:?}");
            let reached: HashSet<&SpaceId> = paths[1..].iter().map(|path| path.last().unwrap()).collect();
            prop_assert_eq!(reached.len(), paths.len() - 1);
            for index in 0..8 {
                let other = space(index);
                let through = line_above(&other, |at| links.get(at).cloned()).contains(&id);
                prop_assert_eq!(reached.contains(&other), through && other != id, "{}", other);
            }
        }

        /// The walk down enters no space `enter` refuses, nor what lies
        /// below one.
        #[test]
        fn the_paths_below_enter_no_refused_space(
            links in links(),
            start in 0..8u8,
            refused in prop::collection::hash_set(0..8u8, 0..4),
        ) {
            let id = space(start);
            let refused: HashSet<SpaceId> = refused.into_iter().map(space).collect();
            let paths = paths_below(&id, children_of(&links), |space| !refused.contains(space));
            for path in &paths {
                prop_assert!(path[1..].iter().all(|space| !refused.contains(space)), "{path:?}");
            }
        }
    }
}
