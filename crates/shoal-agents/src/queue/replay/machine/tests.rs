use shoal_daemon_base::run_usage::{RunHistory, RunKey, RunUsage};
use shoal_protocol::{priority::Priority, rank::Tier};
use shoal_schedule::ranking::Ranking;

use super::*;
use crate::queue::replay::{Estimates, RunOf, STEP};

const GIB: u64 = 1 << 30;

/// A command estimated at 8 GiB that peaks at 12 GiB, in `state`.
fn command(state: State) -> Work {
    let arrival = Arrival {
        id: "command".into(),
        kind: WaitKind::Command,
        repository: None,
        space: None,
        priority: Priority::NORMAL,
        tier: Tier::New,
        at: UnixTime::EPOCH,
        light: false,
        run: None,
        estimate: Some(8 * GIB),
        peak: 12 * GIB,
        curve: None,
        runs_for: Some(Duration::from_secs(600)),
        started_at: UnixTime::EPOCH,
        pooled: false,
    };
    Work {
        arrival,
        state,
        started: true,
        ran: Duration::ZERO,
        estimate: JobCost::counted_at(8 * GIB).estimate,
        followed: None,
        may_use: None,
        after_stop: false,
        claim: None,
        pooled: false,
    }
}

fn whole(work: &Work) -> Option<u64> {
    match work.weighed() {
        limits::Work::Measured { footprint, .. } => footprint.map(|footprint| footprint.whole),
        _ => None,
    }
}

#[test]
fn a_paused_command_weighs_at_least_the_peak_it_holds_beside_outside_memory() {
    let paused = command(State::Waiting {
        since: UnixTime::EPOCH,
        resumes: Some(Resume::Paused(Duration::from_secs(300))),
    });
    assert_eq!(whole(&paused), Some(12 * GIB));
    let waiting = command(State::Waiting {
        since: UnixTime::EPOCH,
        resumes: None,
    });
    assert_eq!(whole(&waiting), Some(8 * GIB));
}

/// A machine whose work may use 16 GiB on 8 cores, with no work of its
/// own.
fn idle_machine() -> Machine {
    let memory = Memory {
        work: 16 * GIB,
        critical: 16 * GIB,
        swap: None,
    };
    let estimator = Estimator::new(Estimates::Recorded, HashMap::new());
    let memory = (memory, Outside::default());
    let cpu = Cpu {
        cores: 8,
        agent_millicores: 250,
    };
    Machine::new(memory, cpu, Vec::new(), estimator, UnixTime::EPOCH)
}

#[test]
fn a_machine_bids_for_an_offer_admission_picks_and_starts_it_once_won() {
    let mut machine = idle_machine();
    let job = Arrival {
        kind: WaitKind::Job,
        estimate: Some(4 * GIB),
        peak: 4 * GIB,
        pooled: true,
        ..command(State::queued(UnixTime::EPOCH)).arrival
    };
    let id = job.id.clone();
    machine.offer(job, 2);

    machine.step(&Ranking, STEP);
    assert_eq!(machine.bids().get(&id), Some(&Bidding { displaces: false }));
    assert_eq!(machine.take_pooled_events(), Vec::new());

    machine.grant(&id, Some(Duration::from_secs(600)));
    machine.step(&Ranking, STEP);
    assert_eq!(machine.bids(), HashMap::new());
    assert_eq!(
        machine.take_pooled_events(),
        vec![(id, PooledEvent::Started(UnixTime::EPOCH + STEP))]
    );
}

/// A machine of 16 GiB, critical past 10, that calibrates the estimates of
/// a CI job whose three earlier runs each held 4 GiB.
fn calibrating_machine(job: Arrival) -> Machine {
    let memory = Memory {
        work: 16 * GIB,
        critical: 10 * GIB,
        swap: None,
    };
    let key = job.run.clone().expect("a job of a key").key;
    let mut history = RunHistory::default();
    for run in 0..3 {
        let usage = RunUsage {
            ended_at: UnixTime::from_seconds(run),
            peak_memory: 4 * GIB,
            duration: Duration::from_secs(600),
            whole: true,
            oom_killed: false,
            estimate: None,
            pauses: Vec::new(),
            stop: None,
            curve: Default::default(),
            after_stop: false,
            failed: false,
            shortfall: None,
        };
        history.record(&key, &usage);
    }
    let estimator = Estimator::new(
        Estimates::Calibrated,
        HashMap::from([("repo".into(), history)]),
    );
    let cpu = Cpu {
        cores: 8,
        agent_millicores: 250,
    };
    let memory = (memory, Outside::default());
    Machine::new(memory, cpu, vec![job], estimator, UnixTime::EPOCH)
}

#[test]
fn a_protection_stop_raises_the_estimate_to_what_the_run_held_not_its_peak() {
    let job = Arrival {
        kind: WaitKind::Job,
        run: Some(RunOf {
            repository: "repo".into(),
            key: RunKey::CiJob {
                workflow: "ci.yml".into(),
                name: "rust".into(),
            },
        }),
        curve: Some(RunCurve::of_memory(
            Duration::from_secs(60),
            vec![4 * GIB, 12 * GIB, 24 * GIB],
        )),
        peak: 24 * GIB,
        runs_for: Some(Duration::from_secs(180)),
        ..command(State::queued(UnixTime::EPOCH)).arrival
    };
    let mut machine = calibrating_machine(job);
    let counted = |machine: &Machine| {
        let work = machine.work.first()?;
        Some(work.estimate?.memory)
    };

    machine.step(&Ranking, STEP);
    let first = counted(&machine).expect("the job started");
    while counted(&machine) == Some(first) {
        assert!(machine.now < UnixTime::from_seconds(600), "never stopped");
        machine.step(&Ranking, STEP);
    }

    let raised = counted(&machine).expect("a calibrated estimate");
    assert!(
        (12 * GIB..24 * GIB).contains(&raised),
        "{} GiB",
        raised / GIB
    );
}
