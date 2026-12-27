use std::{collections::HashMap, time::Duration};

use shoal_protocol::{priority::Priority, rank::Tier, time::UnixTime};

use super::*;
use crate::queue::replay::{
    Cpu, Estimates, HORIZON, Load, Memory, Outside, Policy, Reaction, Recording, RunCurve, replay,
};

const GIB: u64 = 1 << 30;
const MINUTE: Duration = Duration::from_secs(60);

fn at(seconds: i64) -> UnixTime {
    UnixTime::from_seconds(1_000_000 + seconds)
}

/// A command that arrived at `seconds`, started `waited` later, and ran
/// for two hours at 4 cores and 8 GiB.
fn command(name: &str, seconds: i64, waited: i64) -> Arrival {
    Arrival {
        id: name.to_owned().into(),
        kind: WaitKind::Command,
        repository: None,
        space: Some(name.to_owned().into()),
        priority: Priority::NORMAL,
        tier: Tier::New,
        at: at(seconds),
        light: false,
        run: None,
        estimate: Some(8 * GIB),
        peak: 8 * GIB,
        curve: Some(RunCurve::steady(4000)),
        runs_for: Some(MINUTE * 120),
        started_at: at(seconds + waited),
        pooled: false,
        follows: None,
        needs: Vec::new(),
        exclusive: Vec::new(),
    }
}

/// A machine of 16 cores whose work may use 32 GiB.
fn recording(arrivals: Vec<Arrival>) -> Recording {
    Recording {
        memory: Memory {
            work: 32 * GIB,
            critical: 32 * GIB,
            swap: None,
        },
        cpu: Cpu {
            cores: 16,
            agent_millicores: 250,
        },
        load: Load::default(),
        arrivals,
        history: HashMap::new(),
        outside: Outside::default(),
        policy: Policy::default(),
        reaction: Reaction::default(),
    }
}

#[test]
fn recorded_usage_counts_each_run_from_its_recorded_start() {
    let recording = recording(vec![command("a", 0, 0), command("b", 0, 3600)]);

    let usage = recorded_usage(&recording);

    // a alone for an hour, both for an hour, b alone for an hour.
    let mean = usage.mean.overall.expect("work ran");
    assert!((mean.cpu - 1.0 / 3.0).abs() < 0.01, "{mean:?}");
    assert!((mean.memory - 1.0 / 3.0).abs() < 0.01, "{mean:?}");
    assert_eq!(usage.series.overall.len(), 180);
}

#[test]
fn a_replay_that_starts_what_waited_on_a_machine_with_room_strays_from_the_recording() {
    let recording = recording(vec![command("a", 0, 0), command("b", 0, 3600)]);
    let report = replay(&recording, HORIZON, Estimates::Recorded);

    let fidelity = Fidelity::of(&recording, &report);

    // The replay runs both at once for two hours, where the machine ran
    // them an hour apart: a quarter of the cores apart in the first hour,
    // none in the second.
    let error = fidelity.hourly_error.expect("both cover hours");
    assert!((0.1..0.2).contains(&error.cpu), "{}", fidelity.render());
    let waits = fidelity.waits[&WaitKind::Command];
    let recorded = waits.recorded.expect("both started");
    assert_eq!(recorded.max, 3600, "{}", fidelity.render());
    let replayed = waits.replayed.expect("both started");
    assert!(replayed.max <= 60, "{}", fidelity.render());
}
