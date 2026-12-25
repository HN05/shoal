use super::*;
use crate::snapshot::{CommandRef, CommandWait};
use crate::stopping::{RunningRun, Work as Stopped};
use std::{collections::HashSet, time::Duration};

fn command(id: &str, space: &str) -> CommandRef {
    CommandRef {
        id: id.into(),
        space: Some(space.into()),
        label: format!("shoal run {id}"),
    }
}

fn wait(snapshot: &mut Snapshot, waiter: CommandRef, holder: CommandRef) {
    snapshot.command_waits.push(CommandWait {
        waiter,
        holder,
        dependency: Dependency::Lock,
    });
}

/// A paused command's resume, which waits in the queue for `space`.
fn resume(snapshot: &mut Snapshot, id: &str, space: &str) {
    entry(
        snapshot,
        id,
        Work::OneShot {
            space: Some(space.into()),
        },
    );
}

#[test]
fn a_paused_holder_s_resume_ranks_with_the_command_blocked_on_its_lock() {
    let mut snapshot = Snapshot::default();
    space(&mut snapshot, "low", Tier::New, 1);
    space(&mut snapshot, "high", Tier::New, 2);
    prioritize(&mut snapshot, "low", Priority::LOW);
    prioritize(&mut snapshot, "high", Priority::URGENT);
    resume(&mut snapshot, "doctest", "low");
    wait(
        &mut snapshot,
        command("lint", "high"),
        command("doctest", "low"),
    );
    let rank = rank_of(&snapshot, "doctest");
    assert_eq!(rank.priority, Priority::URGENT);
    assert_eq!(
        rank.priority_from,
        inherited("shoal run lint", Dependency::Lock)
    );
    // The holder's space keeps its own rank.
    let spaces = Ranking.spaces_in_order(&snapshot, &["low".into()]);
    assert_eq!(spaces, [("low".into(), Priority::LOW)]);
}

#[test]
fn rank_passes_along_a_chain_of_waits_and_ends_in_a_cycle() {
    let mut snapshot = Snapshot::default();
    for (id, created) in [("a", 1), ("b", 2), ("c", 3)] {
        space(&mut snapshot, id, Tier::New, created);
    }
    prioritize(&mut snapshot, "a", Priority::URGENT);
    prioritize(&mut snapshot, "b", Priority::LOW);
    prioritize(&mut snapshot, "c", Priority::LOW);
    resume(&mut snapshot, "third", "c");
    wait(&mut snapshot, command("first", "a"), command("second", "b"));
    wait(&mut snapshot, command("second", "b"), command("third", "c"));
    wait(&mut snapshot, command("third", "c"), command("second", "b"));
    let rank = rank_of(&snapshot, "third");
    assert_eq!(rank.priority, Priority::URGENT);
    assert_eq!(
        rank.priority_from,
        inherited("shoal run second", Dependency::Lock)
    );
}

#[test]
fn a_running_holder_stops_in_the_band_of_the_command_waiting_for_it() {
    let mut snapshot = Snapshot::default();
    space(&mut snapshot, "low", Tier::New, 1);
    space(&mut snapshot, "high", Tier::New, 2);
    prioritize(&mut snapshot, "low", Priority::LOW);
    prioritize(&mut snapshot, "high", Priority::URGENT);
    let run = |id: &str, space: &str| RunningRun {
        id: id.into(),
        space: Some(space.into()),
        running_for: Duration::from_secs(60),
        paused: false,
    };
    snapshot.running.runs = vec![
        run("doctest", "low"),
        run("lint", "high"),
        run("other", "low"),
    ];
    wait(
        &mut snapshot,
        command("lint", "high"),
        command("doctest", "low"),
    );
    let order = Ranking.stop_order(&snapshot);
    let bands: Vec<(String, Option<Band>)> = (order.stops().iter())
        .map(|stop| match &stop.work {
            Stopped::Run(id) => (id.to_string(), stop.band),
            _ => unreachable!("only commands run"),
        })
        .collect();
    let urgent = Some(Band::Ranked {
        priority: Priority::URGENT,
        tier: Tier::New,
    });
    let low = Some(Band::Ranked {
        priority: Priority::LOW,
        tier: Tier::New,
    });
    assert_eq!(bands[0], ("other".to_string(), low));
    let rest: HashSet<_> = bands[1..].iter().cloned().collect();
    let expected = [
        ("doctest".to_string(), urgent),
        ("lint".to_string(), urgent),
    ];
    assert_eq!(rest, expected.into_iter().collect());
}
