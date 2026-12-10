//! Properties of the stop order `shoal-schedule` decides, which lives
//! below `shoal-core`'s property-test configuration, so they run here.
use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};

use crate::time::UnixTime;
use proptest::{prelude::*, sample::select};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{priority::Priority, rank::Tier};
use shoal_schedule::stopping::{
    RankedSpace, Running, RunningAgent, RunningDemo, RunningJob, RunningRun, Stop, StopOrder, Work,
};

const SPACES: usize = 4;

fn space(at: usize) -> SpaceId {
    format!("space-{at}").into()
}

/// The ranks of the spaces, in start order, each at a priority and tier.
fn ranked() -> impl Strategy<Value = Vec<RankedSpace>> {
    let rank = (
        select(vec![Priority::LOW, Priority::NORMAL, Priority::URGENT]),
        select(vec![Tier::New, Tier::Started, Tier::Finishing]),
    );
    proptest::collection::vec(rank, SPACES).prop_map(|ranks| {
        (ranks.into_iter().enumerate())
            .map(|(at, (priority, tier))| RankedSpace {
                space: space(at),
                priority,
                tier,
            })
            .collect()
    })
}

/// Running work in the spaces, one agent at most in each, idle or working
/// and with or without a memory reading, with commands, demos and jobs.
fn running() -> impl Strategy<Value = Running> {
    let agent = (
        proptest::option::of(any::<bool>()),
        proptest::option::of(0..4096u64),
    );
    let agents = proptest::collection::vec(agent, SPACES);
    let runs = proptest::collection::vec((0..SPACES, 1..100u64), 0..4);
    let demos = proptest::collection::vec((0..SPACES, 1..100i64), 0..3);
    let jobs = proptest::collection::vec(1..100i64, 0..3);
    (agents, runs, demos, jobs).prop_map(|(agents, runs, demos, jobs)| Running {
        agents: (agents.into_iter().enumerate())
            .filter_map(|(at, (idle, memory))| {
                Some(RunningAgent {
                    execution: format!("agent-{at}").into(),
                    space: space(at),
                    light: false,
                    running_for: Duration::from_secs(100),
                    interacted_at: None,
                    idle_since: idle?.then(|| UnixTime::from_seconds(1)),
                    memory_bytes: memory.map(|mib| mib << 20),
                })
            })
            .collect(),
        runs: (runs.into_iter().enumerate())
            .map(|(at, (space_at, seconds))| RunningRun {
                id: format!("run-{at}").into(),
                space: Some(space(space_at)),
                running_for: Duration::from_secs(seconds),
                paused: false,
            })
            .collect(),
        demos: (demos.into_iter().enumerate())
            .map(|(at, (space_at, started))| RunningDemo {
                execution: format!("demo-{at}").into(),
                space: space(space_at),
                started: UnixTime::from_seconds(started),
            })
            .collect(),
        jobs: (jobs.into_iter().enumerate())
            .map(|(at, started)| RunningJob {
                space: format!("job-{at}").into(),
                started: UnixTime::from_seconds(started),
            })
            .collect(),
        ..Running::default()
    })
}

/// The parents of a forest of the spaces: each below one before it, or
/// none.
fn parents() -> impl Strategy<Value = HashMap<SpaceId, SpaceId>> {
    let picks = proptest::option::of(any::<prop::sample::Index>());
    proptest::collection::vec(picks, SPACES).prop_map(|picks| {
        (picks.into_iter().enumerate().skip(1))
            .filter_map(|(at, pick)| Some((space(at), space(pick?.index(at)))))
            .collect()
    })
}

/// How much a stop of `stop` loses, least first, as the order ranks it
/// within one priority and tier.
fn loss(stop: &Stop, idle: &HashSet<String>) -> u8 {
    match &stop.work {
        Work::Agent { execution, .. } if idle.contains(execution.as_str()) => 0,
        Work::Run(_) => 1,
        Work::Demo(_) => 2,
        Work::Agent { .. } => 3,
        Work::Job => 4,
    }
}

proptest! {
    #![proptest_config(shoal_core::test_support::properties::config())]

    /// Without a tree, the order holds every piece of work once, the
    /// lowest priority and tier first, the least loss first within one,
    /// and CI jobs last.
    #[test]
    fn work_stops_lowest_rank_first_then_least_loss_and_jobs_last(
        running in running(),
        ranked in ranked(),
    ) {
        let order = StopOrder::new(&running, &ranked);
        let stops = order.stops();
        let held = running.agents.len() + running.runs.len() + running.demos.len();
        prop_assert_eq!(stops.len(), held + running.jobs.len());
        let ranks: HashMap<&SpaceId, (Priority, Tier)> = (ranked.iter())
            .map(|ranked| (&ranked.space, (ranked.priority, ranked.tier)))
            .collect();
        let idle: HashSet<String> = (running.agents.iter())
            .filter(|agent| agent.idle_since.is_some())
            .map(|agent| agent.execution.to_string())
            .collect();
        let key = |stop: &Stop| match stop.work {
            Work::Job => None,
            _ => Some((ranks[stop.space.as_ref().unwrap()], loss(stop, &idle))),
        };
        let keys: Vec<_> = stops.iter().map(key).collect();
        for pair in keys.windows(2) {
            match (&pair[0], &pair[1]) {
                (Some(first), Some(next)) => prop_assert!(first <= next, "{stops:?}"),
                (None, Some(_)) => prop_assert!(false, "a job before other work: {stops:?}"),
                _ => {}
            }
        }
    }

    /// Every agent stops after each agent running below it.
    #[test]
    fn an_agent_stops_after_the_agents_below_it(
        running in running(),
        ranked in ranked(),
        parents in parents(),
    ) {
        let running = Running { parents, ..running };
        let order = StopOrder::new(&running, &ranked);
        let agents: Vec<&Stop> = (order.stops().iter())
            .filter(|stop| stop.agent().is_some())
            .collect();
        prop_assert_eq!(agents.len(), running.agents.len());
        for (at, stop) in agents.iter().enumerate() {
            let space = stop.space.as_ref().unwrap();
            for later in &agents[at + 1..] {
                let below = order.is_below(later.space.as_ref().unwrap(), space);
                prop_assert!(!below, "{later:?} runs below {stop:?}, which stops first");
            }
        }
    }
}
