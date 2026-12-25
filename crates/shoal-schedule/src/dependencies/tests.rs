use std::collections::HashSet;

use super::cases::{self, build_lock, look, look_without_locks, present, sighting};
use super::*;
use shoal_protocol::rank::Dependency;

fn ids(commands: &[&str]) -> HashSet<Command> {
    commands.iter().map(|id| (*id).into()).collect()
}

#[test]
fn each_case_ends_with_the_rank_and_memory_it_asks_for() {
    for case in cases::all() {
        let (graph, present, _) = case.replay(Instant::now());
        let effects = graph.effects(&present);
        let carried: Vec<_> = (effects.carried.iter())
            .map(|carried| {
                (
                    carried.waiter.clone(),
                    carried.holder.clone(),
                    carried.dependency,
                )
            })
            .collect();
        assert_eq!(carried, case.carried, "{}", case.name);
        let yielding: HashSet<Command> = case.yielding.iter().cloned().collect();
        assert_eq!(effects.yielding, yielding, "{}", case.name);
    }
}

#[test]
fn a_cycle_is_reported_once_and_yields_nothing() {
    let case = (cases::all().into_iter())
        .find(|case| case.name == "commands wait for each other")
        .unwrap();
    let start = Instant::now();
    let (mut graph, present, changes) = case.replay(start);
    let doctest_lint: Vec<Command> = vec!["doctest".into(), "lint".into()];
    let cycles: Vec<_> = (changes.iter())
        .filter(|change| matches!(change, Change::Cycle(_)))
        .collect();
    assert_eq!(cycles, [&Change::Cycle(doctest_lint)]);
    let again = graph.look(&case.steps[0].look, &present, start + LOOK_EVERY);
    assert!(again.is_empty(), "{again:?}");
}

#[test]
fn a_wait_seen_again_keeps_when_it_was_first_seen() {
    let start = Instant::now();
    let commands = present(&[("doctest", Run::Running), ("lint", Run::Running)]);
    let seen = look(&[sighting("lint", "doctest", build_lock())], &[], &[]);
    let mut graph = Graph::default();
    let first = graph.look(&seen, &commands, start);
    assert!(matches!(first.as_slice(), [Change::Seen(_)]));
    let again = graph.look(&seen, &commands, start + LOOK_EVERY);
    assert!(again.is_empty());
    assert_eq!(graph.waits()[0].since, start);
}

#[test]
fn a_source_missing_from_a_look_ends_its_waits() {
    let start = Instant::now();
    let commands = present(&[("doctest", Run::Paused), ("lint", Run::Running)]);
    let mut graph = Graph::default();
    graph.look(
        &look(&[sighting("lint", "doctest", build_lock())], &[], &[]),
        &commands,
        start,
    );
    let changes = graph.look(&Look::default(), &commands, start + LOOK_EVERY);
    assert!(matches!(changes.as_slice(), [Change::Ended(_)]));
    assert!(graph.effects(&commands).carried.is_empty());
}

#[test]
fn a_forgotten_command_ends_its_waits_and_probes_at_once() {
    let start = Instant::now();
    let commands = present(&[("doctest", Run::Paused), ("lint", Run::Running)]);
    let mut graph = Graph::default();
    let stalled = look_without_locks(&[sighting("lint", "doctest", Resource::Unknown)], &[]);
    graph.look(&stalled, &commands, start);
    assert_eq!(graph.probes().len(), 1);
    graph.forget(&"doctest".into());
    assert!(graph.waits().is_empty() && graph.probes().is_empty());
}

#[test]
fn a_waiter_probes_one_holder_at_a_time() {
    let start = Instant::now();
    let commands = present(&[
        ("doctest", Run::Paused),
        ("test", Run::Paused),
        ("lint", Run::Running),
    ]);
    let stalled = look_without_locks(
        &[
            sighting("lint", "doctest", Resource::Unknown),
            sighting("lint", "test", Resource::Unknown),
        ],
        &[],
    );
    let mut graph = Graph::default();
    graph.look(&stalled, &commands, start);
    let probed: Vec<_> = graph
        .probes()
        .iter()
        .map(|probe| probe.holder.clone())
        .collect();
    assert_eq!(probed, [Command::from("doctest")]);
    // Its probe settles nothing, as the holder never ran, and the other
    // suspicion gets its turn.
    let changes = graph.look(&stalled, &commands, start + PROBE);
    assert!(
        changes.contains(&Change::Untested(("lint".into(), "doctest".into()))),
        "{changes:?}"
    );
    let probed: Vec<_> = graph
        .probes()
        .iter()
        .map(|probe| probe.holder.clone())
        .collect();
    assert_eq!(probed, [Command::from("test")]);
}

#[test]
fn a_refuted_pair_rests_before_it_is_suspected_again() {
    let case = (cases::all().into_iter())
        .find(|case| case.name == "a probe refutes a false inference")
        .unwrap();
    let start = Instant::now();
    let (mut graph, commands, changes) = case.replay(start);
    let pair: Pair = ("lint".into(), "doctest".into());
    assert!(changes.contains(&Change::Refuted(pair)), "{changes:?}");
    let stalled = look(&[], &[sighting("lint", "doctest", Resource::Unknown)], &[]);
    let elapsed = LOOK_EVERY + PROBE;
    graph.look(&stalled, &commands, start + elapsed + LOOK_EVERY);
    assert!(graph.waits().is_empty());
    graph.look(&stalled, &commands, start + elapsed + SUSPICION);
    assert_eq!(graph.waits().len(), 1);
}

#[test]
fn a_waiter_s_demand_waits_for_its_holders_to_end_in_turn() {
    let case = (cases::all().into_iter())
        .find(|case| case.name == "waits pass through a chain")
        .unwrap();
    let (graph, _, _) = case.replay(Instant::now());
    let minutes = |count: u64| Duration::from_secs(60 * count);
    let remaining = |command: &Command| match command.as_str() {
        "doctest" => Some(minutes(2)),
        "lint" => Some(minutes(3)),
        _ => None,
    };
    let delays = graph.delays(remaining);
    assert_eq!(delays.get(&Command::from("lint")), Some(&minutes(2)));
    assert_eq!(delays.get(&Command::from("test")), Some(&minutes(5)));
    // A holder whose end is unknown leaves its waiters' demand as it was.
    let unknown = graph.delays(|command| (command.as_str() == "lint").then(|| minutes(3)));
    assert_eq!(unknown.keys().cloned().collect::<HashSet<_>>(), ids(&[]));
}

#[test]
fn commands_that_wait_for_each_other_have_no_delay() {
    let case = (cases::all().into_iter())
        .find(|case| case.name == "commands wait for each other")
        .unwrap();
    let (graph, _, _) = case.replay(Instant::now());
    assert!(graph.delays(|_| Some(Duration::from_secs(60))).is_empty());
}

#[test]
fn a_probe_carries_rank_only_while_it_lasts() {
    let start = Instant::now();
    let commands = present(&[("doctest", Run::Paused), ("lint", Run::Running)]);
    let stalled = look_without_locks(&[sighting("lint", "doctest", Resource::Unknown)], &[]);
    let mut graph = Graph::default();
    graph.look(&stalled, &commands, start);
    let dependencies: Vec<_> = (graph.effects(&commands).carried.into_iter())
        .map(|carried| carried.dependency)
        .collect();
    assert_eq!(dependencies, [Dependency::Probe]);
    graph.look(&stalled, &commands, start + PROBE);
    assert!(graph.effects(&commands).carried.is_empty());
}

#[test]
fn a_corroborated_probe_ranks_its_holder_until_the_suspicion_lapses() {
    let case = (cases::all().into_iter())
        .find(|case| case.name == "a probe corroborates a suspicion")
        .unwrap();
    let start = Instant::now();
    let (mut graph, commands, changes) = case.replay(start);
    let pair: Pair = ("lint".into(), "doctest".into());
    assert!(changes.contains(&Change::Corroborated(pair)), "{changes:?}");
    let still = look_without_locks(&[], &[("doctest", Cpu::Idle), ("lint", Cpu::Used)]);
    graph.look(&still, &commands, start + SUSPICION - LOOK_EVERY);
    assert_eq!(graph.effects(&commands).carried.len(), 1);
    let changes = graph.look(&still, &commands, start + SUSPICION);
    assert!(graph.effects(&commands).carried.is_empty());
    assert!(changes.is_empty(), "{changes:?}");
}

#[test]
fn a_look_that_measured_no_cpu_time_settles_no_probe() {
    let start = Instant::now();
    let paused = present(&[("doctest", Run::Paused), ("lint", Run::Running)]);
    let running = present(&[("doctest", Run::Running), ("lint", Run::Running)]);
    let stalled = look_without_locks(&[sighting("lint", "doctest", Resource::Unknown)], &[]);
    let mut graph = Graph::default();
    graph.look(&stalled, &paused, start);
    graph.look(&look_without_locks(&[], &[]), &running, start + LOOK_EVERY);
    let changes = graph.look(&stalled, &paused, start + PROBE);
    assert!(
        changes.contains(&Change::Untested(("lint".into(), "doctest".into()))),
        "{changes:?}"
    );
    // Nothing rests the pair, so the suspicion seen again probes again.
    assert_eq!(graph.probes().len(), 1);
}

#[test]
fn a_restarted_daemon_sees_a_lasting_wait_again_at_its_first_look() {
    let commands = present(&[("doctest", Run::Paused), ("lint", Run::Running)]);
    let seen = look(&[sighting("lint", "doctest", build_lock())], &[], &[]);
    let mut restarted = Graph::default();
    restarted.look(&seen, &commands, Instant::now());
    assert_eq!(restarted.effects(&commands).yielding, ids(&["lint"]));
}
