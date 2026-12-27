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

/// `waiter` waits for an exclusive cache that `holder` holds.
fn waits_for_cache(snapshot: &mut Snapshot, waiter: CommandRef, holder: CommandRef) {
    snapshot.command_waits.push(CommandWait {
        waiter,
        holder,
        dependency: Dependency::Cache,
    });
}

#[test]
fn a_paused_command_goes_ahead_of_work_ranked_below_the_one_its_cache_holds_up() {
    let mut snapshot = Snapshot::default();
    for (id, created) in [("low", 1), ("between", 2), ("high", 3)] {
        space(&mut snapshot, id, Tier::New, created);
    }
    prioritize(&mut snapshot, "low", Priority::LOW);
    prioritize(&mut snapshot, "high", Priority::URGENT);
    resume(&mut snapshot, "holder", "low");
    resume(&mut snapshot, "test", "between");
    resume(&mut snapshot, "release", "high");
    waits_for_cache(
        &mut snapshot,
        command("release", "high"),
        command("holder", "low"),
    );
    assert_eq!(order(&snapshot), ["holder", "release", "test"]);
    assert_eq!(
        rank_of(&snapshot, "holder").priority_from,
        inherited("release", Dependency::Cache)
    );
}

#[test]
fn a_wait_raises_no_command_above_the_work_waiting() {
    let mut snapshot = Snapshot::default();
    space(&mut snapshot, "low", Tier::New, 1);
    space(&mut snapshot, "lower", Tier::New, 2);
    prioritize(&mut snapshot, "low", Priority::LOW);
    prioritize(&mut snapshot, "lower", Priority::LOW);
    resume(&mut snapshot, "release", "low");
    resume(&mut snapshot, "holder", "lower");
    waits_for_cache(
        &mut snapshot,
        command("release", "low"),
        command("holder", "lower"),
    );
    for entry in ["release", "holder"] {
        assert_eq!(rank_of(&snapshot, entry).priority, Priority::LOW, "{entry}");
    }
}

/// A paused command of a low space holds a cache that the warming of
/// `target`, which the warming of `generated` builds on, waits for.
fn held_from_a_warming() -> Snapshot {
    let mut snapshot = Snapshot::default();
    space(&mut snapshot, "low", Tier::New, 1);
    prioritize(&mut snapshot, "low", Priority::LOW);
    resume(&mut snapshot, "holder", "low");
    entry(&mut snapshot, "target", warming("target"));
    entry(&mut snapshot, "generated", warming("generated"));
    snapshot.entries[2].awaits = awaiting(&["target"]);
    let warming = CommandRef {
        id: "target".into(),
        space: None,
        label: "warming target".into(),
    };
    waits_for_cache(&mut snapshot, warming, command("holder", "low"));
    snapshot
}

fn all_in_one_repository(snapshot: &mut Snapshot) {
    for entry in &mut snapshot.entries {
        entry.repository = Some("a".into());
    }
}

#[test]
fn a_warming_passes_on_the_rank_of_the_work_that_needs_it() {
    let mut snapshot = held_from_a_warming();
    entry(&mut snapshot, "job", spaceless_job(Tier::Checking));
    snapshot.entries[3].awaits = awaiting(&["generated"]);
    all_in_one_repository(&mut snapshot);
    let rank = rank_of(&snapshot, "holder");
    assert_eq!(rank.priority, Priority::NORMAL);
    assert_eq!(rank.tier, Tier::Checking);
    assert_eq!(rank.priority_from, inherited("job", Dependency::Cache));
}

#[test]
fn a_speculative_warming_raises_no_holder_of_its_cache() {
    let mut snapshot = held_from_a_warming();
    all_in_one_repository(&mut snapshot);
    assert_eq!(rank_of(&snapshot, "holder").priority, Priority::LOW);
}
