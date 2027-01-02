use shoal_daemon_base::run_usage::{RunHistory, RunKey, RunUsage};
use shoal_protocol::{priority::Priority, rank::Tier};
use shoal_schedule::{feedback::Action, ranking::Ranking};

use super::reacting::Leave;
use super::*;
use crate::queue::replay::{Estimates, Policy, Reaction, RunOf, STEP, Swap};

const GIB: u64 = 1 << 30;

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

fn idle_machine() -> Machine {
    idle_machine_under(Load::default(), None)
}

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
    assert_eq!(machine.bids(), [id.clone()].into());
    assert_eq!(machine.take_pooled_events(), Vec::new());

    machine.grant(&id, Some(Duration::from_secs(600)));
    machine.step(&Ranking, STEP);
    assert!(machine.bids().is_empty());
    assert_eq!(
        machine.take_pooled_events(),
        vec![(id, PooledEvent::Started(UnixTime::EPOCH + STEP))]
    );
}

#[test]
fn a_machine_bids_for_an_offer_under_every_policy() {
    for policy in [Policy::Estimates, Policy::Feedback, Policy::Planned] {
        let mut machine = idle_machine().under(policy, Reaction::default());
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
        assert_eq!(machine.bids(), [id].into(), "{policy:?}");
    }
}

#[test]
fn a_lost_bid_frees_its_room_and_its_offer_stays() {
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

    machine.lose(&id);
    assert!(machine.bids().is_empty());
    assert_eq!(machine.in_use(), 0);
    machine.step(&Ranking, STEP);
    assert_eq!(machine.bids(), [id].into(), "it bids for the offer anew");
}

fn needing(id: &str, kind: WaitKind, memory: u64) -> Arrival {
    Arrival {
        id: id.into(),
        kind,
        estimate: Some(memory),
        peak: memory,
        ..command(State::queued(UnixTime::EPOCH)).arrival
    }
}

fn running(machine: &Machine) -> Vec<String> {
    (machine.work.iter())
        .filter(|work| matches!(work.state, State::Running { .. }))
        .map(|work| work.arrival.id.to_string())
        .collect()
}

#[test]
fn a_pending_bid_holds_its_share_of_overlapping_margins_in_replay_and_live() {
    use crate::queue::{
        held_jobs::held_jobs,
        pooled::{ClaimStep, PoolClaim},
    };
    use shoal_protocol::runs::{EstimateSource, Margin};

    let noisy = |memory, margin| {
        Some(Estimate {
            memory,
            source: EstimateSource::Own,
            margin: Some(Margin {
                memory: margin,
                errors: EstimateSource::Own,
            }),
            duration: None,
        })
    };
    let mut machine = idle_machine();
    let mut running = command(State::Running {
        since: UnixTime::EPOCH,
        left: Some(Duration::from_secs(600)),
    });
    running.estimate = noisy(7 * GIB, 3 * GIB);
    running.arrival.peak = 4 * GIB;
    machine.work.push(running);
    machine.offer(
        Arrival {
            pooled: true,
            ..needing("bid", WaitKind::Job, 10 * GIB)
        },
        2,
    );
    let id = QueueEntryId::from("bid");
    machine.find(&id).unwrap().estimate = noisy(10 * GIB, 4 * GIB);

    let pass = machine.pass(&Ranking);
    assert_eq!(
        pass.admission.admitted,
        ["bid"],
        "{:?}",
        pass.admission.held
    );
    assert!(pass.admission.displaced.is_empty());
    let claim = PoolClaim {
        space: "space".to_owned().into(),
        repository: None,
        step: ClaimStep::Bidding,
        work: pass.admission.pooled[&id],
        asked_at_once: false,
    };
    let live = held_jobs(&[claim], &Default::default());
    assert_eq!(live.len(), 1);
    assert_eq!(live[0].cost, JobCost::counted_at(8 * GIB));
    machine.apply(pass);
    let activities = machine.activities();
    assert_eq!(activities.len(), 2);
    assert_eq!(activities[1], live[0].activity());
    let counted = capacity::Agents::count(activities);
    assert_eq!(
        (
            counted.jobs,
            counted.job_reservation,
            counted.margin_reserve
        ),
        (1, 8 * GIB, 3 * GIB)
    );
    let local = needing("local", WaitKind::Command, GIB / 2);
    machine.queue(local, machine.now, None);
    let next = machine.pass(&Ranking);
    assert_eq!(
        next.admission.admitted,
        ["local"],
        "{:?}",
        next.admission.held
    );
    assert!(next.admission.displaced.is_empty());
}

#[test]
fn local_builds_wait_for_four_bids_only_until_their_room_is_free() {
    const JOB: u64 = 4_298_214_604;
    let memory = Memory {
        work: 4 * JOB + 4_000_000_000,
        critical: 4 * JOB + 4_000_000_000,
        swap: None,
    };
    let cpu = Cpu {
        cores: 8,
        agent_millicores: 250,
    };
    let estimator = Estimator::new(Estimates::Recorded, HashMap::new());
    let mut machine = Machine::new(
        (memory, Outside::default()),
        (cpu, Load::default()),
        Vec::new(),
        estimator,
        UnixTime::EPOCH,
    );
    let jobs = ["s154", "s161", "s166", "s174"];
    for id in jobs {
        let job = Arrival {
            pooled: true,
            ..needing(id, WaitKind::Job, JOB)
        };
        machine.offer(job, 2);
    }
    for _ in jobs {
        machine.step(&Ranking, STEP);
    }
    assert_eq!(machine.bids(), jobs.map(QueueEntryId::from).into());

    let local = [
        needing("tests", WaitKind::Command, 7_100_000_000),
        needing("seed", WaitKind::SeedBuild, 7_100_000_000),
    ];
    for arrival in local {
        let since = machine.now;
        machine.queue(arrival, since, None);
    }
    machine.step(&Ranking, STEP);
    assert!(running(&machine).is_empty(), "the bids hold the room");

    for id in jobs {
        machine.withdraw(&id.into());
    }
    for _ in 0..2 {
        machine.step(&Ranking, STEP);
    }
    assert_eq!(running(&machine), ["tests", "seed"]);
}

fn calibrating_machine(job: Arrival) -> Machine {
    machine_after(Duration::from_secs(600), Default::default(), job)
}

fn three_runs(
    history: &mut RunHistory,
    key: &RunKey,
    duration: Duration,
    curves: [shoal_curves::Curve; 3],
) {
    for (run, curve) in (0..).zip(curves) {
        let usage = RunUsage {
            ended_at: UnixTime::from_seconds(run),
            peak_memory: 4 * GIB,
            duration,
            whole: true,
            oom_killed: false,
            estimate: None,
            pauses: Vec::new(),
            stop: None,
            curve,
            after_stop: false,
            failed: false,
            shortfall: None,
            request: None,
            lesson: None,
            arguments: None,
        };
        history.record(key, &usage);
    }
}

/// A machine on which three runs of the key of `job` took `duration` along
/// `curve`.
fn machine_after(duration: Duration, curve: shoal_curves::Curve, job: Arrival) -> Machine {
    let memory = Memory {
        work: 16 * GIB,
        critical: 10 * GIB,
        swap: None,
    };
    let key = job.run.clone().expect("a job of a key").key;
    let mut history = RunHistory::default();
    three_runs(
        &mut history,
        &key,
        duration,
        [(); 3].map(|()| curve.clone()),
    );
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

fn curve_of(readings: Vec<shoal_curves::Reading>) -> shoal_curves::Curve {
    let mut recording = shoal_curves::Recording::new(shoal_curves::READ_STEP);
    for reading in readings {
        recording.record(reading);
    }
    recording.curve()
}

fn followed_command() -> Work {
    let earlier: Vec<_> = (0..3).map(|_| curve_of(later_peak(20))).collect();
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

#[test]
fn a_paused_build_is_planned_for_what_is_left_of_its_run() {
    let minutes = |minutes: u64| Duration::from_secs(minutes * 60);
    let curve = curve_of(later_peak(20));
    let build = Arrival {
        run: Some(RunOf {
            repository: "repo".into(),
            key: RunKey::Command(shoal_protocol::runs::CommandKey::Named("test".into())),
            arguments: None,
        }),
        curve: RunCurve::of(&curve),
        peak: 4 * GIB,
        runs_for: Some(minutes(20)),
        ..command(State::queued(UnixTime::EPOCH)).arrival
    };
    let mut machine = machine_after(minutes(20), curve, build);
    let planned = |machine: &Machine| {
        let mut planned = Default::default();
        machine.make_forecasts(&[], &mut planned);
        let paused = machine.waiting_build(&machine.work[0], &planned);
        let need = paused.build.foreseen(machine.assumed()).need;
        let peak = need.demand.memory.likely.highest();
        (need.lasts.expect("a foretold end"), peak)
    };
    machine.arrive();
    let (whole, peak) = planned(&machine);
    while machine.now < UnixTime::EPOCH + minutes(15) {
        machine.step(&Ranking, STEP);
    }
    machine.pause(&"command".into(), u64::MAX);

    let (rest, peak_left) = planned(&machine);

    assert!(rest < whole, "{rest:?} of {whole:?}");
    assert!(peak_left < peak, "{peak_left} of {peak}");
}

#[test]
fn a_job_this_machine_bids_for_keeps_its_forecast_until_it_runs() {
    let key = RunKey::CiJob {
        workflow: "ci.yml".into(),
        name: "rust".into(),
        labels: vec!["shoal".into()].into(),
    };
    let curve = curve_of(later_peak(20));
    let run = RunOf {
        repository: "repo".into(),
        key,
        arguments: None,
    };
    let job = Arrival {
        kind: WaitKind::Job,
        run: Some(run.clone()),
        curve: RunCurve::of(&curve),
        peak: 4 * GIB,
        estimate: Some(8 * GIB),
        pooled: true,
        ..command(State::queued(UnixTime::EPOCH)).arrival
    };
    let id = job.id.clone();
    let reaction = Reaction {
        forecasting: 2 * STEP,
        ..Reaction::default()
    };
    let machine = machine_after(Duration::from_secs(20 * 60), curve, job.clone());
    let mut machine = Machine {
        ahead: Default::default(),
        ..machine
    }
    .under(Policy::Planned, reaction);
    machine.offer(job, 2);
    // What the bid counts at, and whether a forecast says so.
    let counts = |machine: &Machine| {
        let planned = machine.planned.as_ref().expect("planned starts");
        let running = machine.running_builds(planned);
        let [bid] = running.as_slice() else {
            panic!("{running:?}");
        };
        let bid = bid.build.foreseen(machine.assumed());
        (bid.need.demand.memory.likely.highest(), bid.unfamiliar)
    };

    machine.step(&Ranking, STEP);
    assert_eq!(machine.bids(), [id.clone()].into());
    let (without, unfamiliar) = counts(&machine);
    assert!(unfamiliar);
    assert!(without >= 4 * GIB, "{without}");

    for _ in 0..3 {
        machine.step(&Ranking, STEP);
    }
    assert_eq!(machine.bids(), [id.clone()].into());
    assert!(!counts(&machine).1);

    machine.grant(&id, Some(Duration::from_secs(20 * 60)));
    machine.step(&Ranking, STEP);
    machine.step(&Ranking, STEP);
    let planned = machine.planned.as_ref().expect("planned starts");
    assert!(!planned.keeps(&run));
}

/// A machine under planned starts that won `job`, which needs `memory`.
fn won(memory: u64, foretold: bool) -> Machine {
    let mut machine = bidding(memory, foretold);
    machine.grant(&"job".into(), Some(Duration::from_secs(20 * 60)));
    machine
}

fn bidding(memory: u64, foretold: bool) -> Machine {
    let readings = later_peak(20).into_iter();
    let scaled = |reading: shoal_curves::Reading| shoal_curves::Reading {
        memory: reading.memory / 4 * (memory / GIB),
        ..reading
    };
    let curve = curve_of(readings.map(scaled).collect());
    let run = RunOf {
        repository: "repo".into(),
        key: RunKey::CiJob {
            workflow: "ci.yml".into(),
            name: "rust".into(),
            labels: vec!["shoal".into()].into(),
        },
        arguments: None,
    };
    let job = Arrival {
        id: "job".into(),
        kind: WaitKind::Job,
        run: Some(run),
        curve: RunCurve::of(&curve),
        peak: memory,
        estimate: Some(memory),
        pooled: true,
        ..command(State::queued(UnixTime::EPOCH)).arrival
    };
    let (machine, job) = match foretold {
        true => (
            machine_after(Duration::from_secs(20 * 60), curve, job.clone()),
            job,
        ),
        false => (idle_machine(), Arrival { run: None, ..job }),
    };
    let mut machine = Machine {
        ahead: Default::default(),
        ..machine
    }
    .under(Policy::Planned, Reaction::default());
    let id = job.id.clone();
    machine.offer(job, 2);
    machine.step(&Ranking, STEP);
    assert_eq!(machine.bids(), [id].into());
    machine
}

#[test]
fn a_won_job_that_nothing_foretells_does_not_wait_for_its_own_readings() {
    let mut machine = won(4 * GIB, false);
    machine.step(&Ranking, STEP);
    assert_eq!(running(&machine), ["job"]);
}

#[test]
fn a_won_job_that_needs_most_of_the_machine_takes_its_room_once() {
    let mut machine = won(12 * GIB, true);
    machine.step(&Ranking, STEP);
    assert_eq!(running(&machine), ["job"]);
}

#[test]
fn a_won_job_does_not_count_against_itself_on_a_busy_cpu() {
    let mut machine = won(4 * GIB, true);
    let overload = &machine.settings.overload;
    let busy = Duration::from_secs(overload.warning.cpu_sustained_seconds);
    let all = machine.cores.capacity();
    (machine.cores).record((machine.now - busy, busy), all, overload);
    machine.step(&Ranking, STEP);
    assert_eq!(running(&machine), ["job"]);
}

#[test]
fn a_won_job_waits_until_its_room_is_free() {
    let mut machine = won(8 * GIB, false);
    machine.work.push(command(State::Running {
        since: machine.now,
        left: Some(Duration::from_secs(600)),
    }));
    machine.step(&Ranking, STEP);
    assert_eq!(running(&machine), ["command"]);

    machine.withdraw(&"command".into());
    machine.step(&Ranking, STEP);
    assert_eq!(running(&machine), ["job"]);
}

#[test]
fn a_won_job_and_a_waiting_one_do_not_start_in_the_same_room() {
    let mut machine = won(12 * GIB, true);
    let other = Arrival {
        pooled: false,
        ..needing("other", WaitKind::Job, 12 * GIB)
    };
    let now = machine.now;
    machine.queue(other, now, None);
    machine.step(&Ranking, STEP);
    assert_eq!(running(&machine), ["job"]);
}

#[test]
fn a_won_job_waits_behind_a_command_ranked_above_it() {
    let mut machine = won(12 * GIB, true);
    let urgent = Arrival {
        priority: Priority::URGENT,
        ..needing("urgent", WaitKind::Command, 12 * GIB)
    };
    let now = machine.now;
    machine.queue(urgent, now, None);
    machine.step(&Ranking, STEP);
    assert_eq!(running(&machine), ["urgent"]);
}

#[test]
fn nothing_starts_in_the_room_that_an_open_bid_holds() {
    let mut machine = bidding(8 * GIB, false);
    let now = machine.now;
    machine.queue(needing("other", WaitKind::Command, 12 * GIB), now, None);
    machine.step(&Ranking, STEP);
    assert!(running(&machine).is_empty());

    machine.withdraw(&"job".into());
    machine.step(&Ranking, STEP);
    assert_eq!(running(&machine), ["other"]);
}

/// Both forecasts fit together, and what both may take first does not.
#[test]
fn a_job_does_not_start_in_the_measured_room_of_an_open_bid() {
    let lasts = Duration::from_secs(20 * 60);
    let steady = |memory: u64| {
        let readings = later_peak(20).into_iter();
        let at = |reading| shoal_curves::Reading { memory, ..reading };
        curve_of(readings.map(at).collect())
    };
    let key = |name: &str| RunKey::CiJob {
        workflow: "ci.yml".into(),
        name: name.into(),
        labels: vec!["shoal".into()].into(),
    };
    let job = |id: &str| Arrival {
        run: Some(RunOf {
            repository: "repo".into(),
            key: key(id),
            arguments: None,
        }),
        curve: RunCurve::of(&steady(3 * GIB)),
        runs_for: Some(lasts),
        ..needing(id, WaitKind::Job, 3 * GIB)
    };
    let mut history = RunHistory::default();
    for name in ["bid", "other"] {
        three_runs(
            &mut history,
            &key(name),
            lasts,
            [2, 7, 3].map(|gib| steady(gib * GIB)),
        );
    }
    let machine = idle_machine().under(Policy::Planned, Reaction::default());
    let mut machine = Machine {
        estimator: Estimator::new(
            Estimates::Calibrated,
            HashMap::from([("repo".into(), history)]),
        ),
        ..machine
    };
    machine.memory.work = 14 * GIB;
    let bid = Arrival {
        pooled: true,
        ..job("bid")
    };
    machine.offer(bid, 2);
    machine.step(&Ranking, STEP);
    assert_eq!(machine.bids(), ["bid".into()].into());

    let now = machine.now;
    machine.queue(job("other"), now, None);
    machine.step(&Ranking, STEP);
    assert!(running(&machine).is_empty());

    machine.withdraw(&"bid".into());
    machine.step(&Ranking, STEP);
    assert_eq!(running(&machine), ["other"]);
}
