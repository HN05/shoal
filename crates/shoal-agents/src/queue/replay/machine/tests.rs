use shoal_daemon_base::run_usage::{RunHistory, RunKey, RunUsage};
use shoal_protocol::{priority::Priority, rank::Tier};
use shoal_schedule::{feedback::Action, ranking::Ranking};

use super::reacting::Leave;
use super::*;
use crate::queue::replay::{Estimates, RunOf, STEP, Swap};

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
        follows: None,
        needs: Vec::new(),
        exclusive: Vec::new(),
    };
    Work {
        arrival,
        state,
        started: true,
        ran: Duration::ZERO,
        estimate: JobCost::counted_at(8 * GIB).estimate,
        followed: None,
        outlook: None,
        may_use: None,
        claimed: Vec::new(),
        after_stop: false,
        claim: None,
        pooled: false,
        swapped: 0,
        to_swap: 0,
        leaving: None,
        foreseen: false,
        before: Before::New,
        withheld: None,
        tokens_due: None,
        idle_for: Duration::ZERO,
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
    idle_machine_under(Load::default(), None)
}

/// An idle machine under `load`, beside `swap`.
fn idle_machine_under(load: Load, swap: Option<Swap>) -> Machine {
    let memory = Memory {
        work: 16 * GIB,
        critical: 16 * GIB,
        swap,
    };
    let estimator = Estimator::new(Estimates::Recorded, HashMap::new());
    let memory = (memory, Outside::default());
    let cpu = Cpu {
        cores: 8,
        agent_millicores: 250,
    };
    Machine::new(memory, (cpu, load), Vec::new(), estimator, UnixTime::EPOCH)
}

/// A machine with `disk` GiB of swap that paused its running command.
fn after_a_pause(disk: u64) -> Machine {
    let swap = Swap {
        ram: 17 * GIB,
        disk: disk * GIB,
        used_percent: 100,
        judges_overlap: true,
    };
    let mut machine = idle_machine_under(Load::default(), Some(swap));
    machine.work.push(command(State::Running {
        since: UnixTime::EPOCH,
        left: Some(Duration::from_secs(600)),
    }));
    machine.pause(&"command".into(), u64::MAX);
    machine
}

#[test]
fn a_pause_moves_no_more_to_swap_than_is_free() {
    for (disk, resident) in [(0, 12), (4, 8), (16, 0)] {
        let machine = after_a_pause(disk);
        assert_eq!(machine.in_use(), resident * GIB, "{disk} GiB of swap");
        assert!(!machine.swap_full(), "{disk} GiB of swap");
    }
}

#[test]
fn a_command_that_ends_before_its_pause_is_due_leaves_nothing_to_free() {
    let mut machine = idle_machine();
    machine.reaction.delay = Duration::from_secs(20);
    machine.work.push(Work {
        to_swap: GIB,
        ..command(State::Running {
            since: UnixTime::EPOCH,
            left: Some(Duration::ZERO),
        })
    });
    machine.leave(0, Leave::Pause);

    machine.finish();

    assert_eq!((machine.work[0].to_swap, machine.leaving()), (0, false));
}

#[test]
fn a_freeze_moves_what_was_asked_for_however_late_it_takes_effect() {
    for delay in [0, 20] {
        let swap = Swap {
            ram: 17 * GIB,
            disk: 16 * GIB,
            used_percent: 100,
            judges_overlap: true,
        };
        let mut machine = idle_machine_under(Load::default(), Some(swap));
        machine.reaction.delay = Duration::from_secs(delay);
        machine.work.push(command(State::Running {
            since: UnixTime::EPOCH,
            left: Some(Duration::from_secs(600)),
        }));
        let id = QueueEntryId::from("command".to_owned());

        machine.carry_out(&Ranking, Action::Freeze(id.clone()));
        machine.carry_out(&Ranking, Action::Swap(id, GIB));
        machine.now = machine.now + Duration::from_secs(delay);
        machine.take_effect();

        let work = &machine.work[0];
        assert_eq!((work.swapped, work.to_swap), (GIB, 0), "{delay} s");
    }
}

#[test]
fn tokens_leave_and_return_once_the_machine_reacts() {
    let mut machine = idle_machine();
    machine.reaction.delay = STEP;
    machine.work.push(command(State::Running {
        since: UnixTime::EPOCH,
        left: None,
    }));
    let id: QueueEntryId = "command".into();

    machine.carry_out(&Ranking, Action::WithholdTokens(id.clone()));
    assert_eq!(machine.work[0].withheld, None);
    machine.now = machine.now + STEP;
    machine.take_effect();
    assert_eq!(machine.work[0].withheld, Some(12 * GIB));

    machine.carry_out(&Ranking, Action::ReturnTokens(id));
    assert_eq!(machine.work[0].withheld, Some(12 * GIB));
    machine.now = machine.now + STEP;
    machine.take_effect();
    assert_eq!(machine.work[0].withheld, None);
}

#[test]
fn a_restarted_command_is_fresh_however_long_it_ran_before() {
    let mut machine = after_a_pause(4);
    machine.work[0].ran = Duration::from_secs(300);
    let response = Duration::from_secs(20);
    assert!(!machine.work[0].fresh(response));

    machine.stop_for_protection(0);

    assert!(machine.work[0].fresh(response));
}

#[test]
fn a_stopped_paused_command_frees_its_memory_and_waits_to_start_over() {
    let mut machine = after_a_pause(4);

    machine.stop_for_protection(0);

    assert_eq!((machine.in_use(), machine.swap_used()), (0, 0));
    assert_eq!(machine.work[0].state, State::queued(UnixTime::EPOCH));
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
            request: None,
            lesson: None,
            arguments: None,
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
    Machine::new(
        memory,
        (cpu, Load::default()),
        vec![job],
        estimator,
        UnixTime::EPOCH,
    )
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
                labels: vec!["shoal".into()].into(),
            },
            arguments: None,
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

/// The readings of a run that holds 4 GiB from its tenth minute to its
/// twelfth and 1 GiB otherwise, at a core, for `minutes`.
fn later_peak(minutes: u32) -> Vec<shoal_curves::Reading> {
    (1..=minutes * 12)
        .map(|step| shoal_curves::Reading {
            at: shoal_curves::READ_STEP * step,
            memory: if (120..144).contains(&step) {
                4 * GIB
            } else {
                GIB
            },
            cpu: Some(shoal_curves::Cpu::Cores(1.0)),
            concurrency: None,
            programs: shoal_curves::Programs::new(),
            fifo: shoal_curves::FifoUse::Unknown,
        })
        .collect()
}

/// A command whose estimate adds 6 GiB for how far its predictions miss,
/// five minutes into a run that follows its three earlier runs of 20
/// minutes, each of which held 4 GiB from its tenth minute to its twelfth
/// and 1 GiB otherwise. Its forecast counts it at 10 GiB: its peak and its
/// margin.
fn followed_command() -> Work {
    let curve = |readings: Vec<shoal_curves::Reading>| {
        let mut recording = shoal_curves::Recording::new(shoal_curves::READ_STEP);
        for reading in readings {
            recording.record(reading);
        }
        recording.curve()
    };
    let earlier: Vec<_> = (0..3).map(|_| curve(later_peak(20))).collect();
    let mut followed = Followed::new(Some(shoal_curves::Forecast::new(
        &earlier,
        None,
        Default::default(),
    )));
    for reading in later_peak(5) {
        followed.record(reading);
    }
    let margin = shoal_protocol::runs::Margin {
        memory: 6 * GIB,
        errors: shoal_protocol::runs::EstimateSource::Own,
    };
    let running = State::Running {
        since: UnixTime::EPOCH,
        left: Some(Duration::from_secs(15 * 60)),
    };
    let mut work = command(running);
    work.arrival.peak = GIB;
    work.arrival.runs_for = Some(Duration::from_secs(20 * 60));
    work.estimate = Some(shoal_protocol::runs::Estimate {
        memory: 20 * GIB,
        margin: Some(margin),
        ..work.estimate.expect("an estimate")
    });
    work.followed = Some(followed);
    work
}

#[test]
fn admission_s_timeline_counts_free_swap_as_room_only_under_loads_that_cover_the_reserve() {
    let swap = Swap {
        ram: 20 * GIB,
        disk: 8 * GIB,
        used_percent: 100,
        judges_overlap: true,
    };
    let timeline_swap = |load| {
        let machine = idle_machine_under(load, Some(swap));
        machine.limits(&StopOrder::default()).timeline.swap
    };

    assert_eq!(timeline_swap(Load::Light), 0);
    assert_eq!(timeline_swap(Load::Balanced), 8 * GIB);
}

/// Capped at 8 GiB, the command counts at 8 GiB, its margin cut to 4.
/// Its rest holds its whole margin, as the daemon predicts it, and only
/// its count takes the cap: past its peak it holds 7 GiB of the 8. Past its
/// predicted end it still keeps the margin it counts at.
#[test]
fn a_capped_run_s_relief_takes_its_rest_at_its_whole_margin_and_keeps_its_capped_one() {
    let work = followed_command();

    let relief = work
        .relief(MachineCap::at(8 * GIB))
        .expect("a running command");

    assert_eq!(relief.at(0), 0, "{relief:?}");
    assert_eq!(relief.at(relief.len() - 1), GIB, "{relief:?}");
    assert_eq!(relief.at(relief.len()), 4 * GIB, "{relief:?}");
}
