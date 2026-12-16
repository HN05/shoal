use super::*;
use shoal_protocol::runs::CommandStop;
use std::sync::{Arc, Mutex};

const GIB: u64 = 1 << 30;

/// The footprint of a run expected to use `bytes`, without a margin.
fn certain(bytes: u64) -> Footprint {
    Footprint {
        whole: bytes,
        central: bytes,
    }
}

/// An admitted command of `expected` bytes, holding `using` bytes, whose
/// pauses and resumes `pausings` records.
fn admitted_command(
    queue: &AgentQueue,
    expected: u64,
    using: u64,
) -> (OneShotAdmission<'_>, Arc<Mutex<Vec<Pausing>>>) {
    let admission = waiting_command(queue, expected);
    let pausings = Arc::new(Mutex::new(Vec::new()));
    let recorded = pausings.clone();
    admission.pauses_with(move |pausing| recorded.lock().unwrap().push(pausing));
    admission.admit_now();
    admission.using(using, 0);
    (admission, pausings)
}

/// A command of `expected` bytes waiting for admission.
fn waiting_command(queue: &AgentQueue, expected: u64) -> OneShotAdmission<'_> {
    let estimate = shoal_protocol::runs::Estimate {
        memory: expected,
        source: shoal_protocol::runs::EstimateSource::Own,
        margin: None,
        duration: None,
    };
    let measured = Measured {
        kind: MeasuredKind::Command(CommandKey::Named("test".into())),
        estimate: Some(estimate),
        per_job: None,
    };
    let serving = Serving {
        space: "space".into(),
        queued_after: 0,
    };
    let repository: RepositoryId = "repo".into();
    queue.request_measured(&repository, Some(serving), measured, false, |_| {})
}

#[test]
fn only_a_start_by_hand_marks_a_run_started_by_hand() {
    let queue = AgentQueue::default();
    let (admitted, started, now, running) = (
        waiting_command(&queue, GIB),
        waiting_command(&queue, GIB),
        waiting_command(&queue, GIB),
        waiting_command(&queue, GIB),
    );

    queue.admit_oneshot(&admitted.id());
    queue.start_oneshot(&started.id());
    now.admit_now();
    running.admit_running();

    let by_hand: Vec<_> = (queue.running_measured().into_iter())
        .map(|run| (run.id, run.by_hand))
        .collect();
    let expected = [
        (admitted.id(), false),
        (started.id(), true),
        (now.id(), true),
        (running.id(), false),
    ];
    assert_eq!(by_hand, expected);
}

#[test]
fn a_paused_command_waits_to_resume_at_what_it_has_yet_to_use() {
    let queue = AgentQueue::default();
    let (admission, pausings) = admitted_command(&queue, 8 * GIB, 6 * GIB);
    let id = admission.id();
    assert!(queue.waiting_oneshots().is_empty());

    assert!(queue.pause_measured(&id, "higher-ranked work"));
    assert!(!queue.pause_measured(&id, "higher-ranked work"), "once");
    // Until its wrapper reports the reclaim, it waits for no resume, even
    // where swap it held before shows.
    admission.using(6 * GIB, 5 * GIB);
    assert!(queue.waiting_oneshots().is_empty());
    let reclaiming = queue.running_measured()[0].pause;
    assert!(matches!(reclaiming, PauseState::Reclaiming { .. }));
    // The reclaim's end carries its readings, which count with it.
    admission.reclaimed(GIB, 5 * GIB);
    let [waiting] = queue.waiting_oneshots().try_into().ok().unwrap();
    assert_eq!(waiting.id, id);
    assert!(matches!(waiting.work, OneShotWork::Measured(_)));
    assert_eq!(waiting.weight, Some(7 * GIB));
    assert_eq!(waiting.footprint, Some(certain(8 * GIB)));
    let [admitted] = queue.admitted_oneshots().try_into().ok().unwrap();
    assert!(admitted.paused);
    assert_eq!(queue.paused_swap(), 5 * GIB);

    // One that holds more in swap than its estimate leaves resumes for that.
    admission.using(GIB, 9 * GIB);
    let [waiting] = queue.waiting_oneshots().try_into().ok().unwrap();
    assert_eq!(waiting.weight, Some(9 * GIB));
    // All it uses is what it holds, in RAM and swap, past its estimate.
    assert_eq!(waiting.footprint, Some(certain(10 * GIB)));

    assert_eq!(queue.admit_oneshot(&id), Some(true));
    assert_eq!(
        *pausings.lock().unwrap(),
        [Pausing::Pause("higher-ranked work".into()), Pausing::Resume]
    );
    assert!(queue.waiting_oneshots().is_empty());
    assert_eq!(queue.paused_swap(), 0);
}

#[test]
fn a_run_that_cannot_pause_is_not_paused() {
    let queue = AgentQueue::default();
    let measured = Measured {
        kind: MeasuredKind::Command(CommandKey::Named("test".into())),
        estimate: None,
        per_job: None,
    };
    let repository: RepositoryId = "repo".into();
    let admission = queue.request_measured(&repository, None, measured, false, |_| {});
    assert!(
        !queue.pause_measured(&admission.id(), "waiting"),
        "not admitted"
    );
    admission.admit_now();
    assert!(!queue.pause_measured(&admission.id(), "no pause"));
}

#[test]
fn a_cancelled_paused_command_runs_no_more() {
    let queue = AgentQueue::default();
    let (admission, pausings) = admitted_command(&queue, 8 * GIB, 6 * GIB);
    let id = admission.id();
    assert!(queue.pause_measured(&id, "higher-ranked work"));
    assert!(queue.cancel_waiting(&id, "cancelled in the queue"));
    assert_eq!(
        pausings.lock().unwrap().last(),
        Some(&Pausing::Cancel("cancelled in the queue".into()))
    );
    assert!(queue.waiting_oneshots().is_empty());
    assert!(
        !queue.stop_measured(&id, CommandStop::LongPause, "load"),
        "nothing left to stop"
    );
}

#[test]
fn a_run_keeps_its_estimate_each_pause_and_what_stopped_it() {
    let queue = AgentQueue::default();
    let (admission, _) = admitted_command(&queue, 8 * GIB, GIB);
    let id = admission.id();
    assert!(queue.pause_measured(&id, "higher-ranked work"));
    assert_eq!(queue.admit_oneshot(&id), Some(true));
    let displaced = CommandStop::Displaced { by: None };
    assert!(queue.stop_measured(&id, displaced.clone(), "higher-ranked work"));

    let kept = admission.kept();

    assert_eq!(
        (kept.estimate, kept.pauses.len(), kept.stop),
        (Some(8 * GIB), 1, Some(displaced))
    );
}

/// A protection stop past what an idle machine let the run use then
/// raises its estimate, so it does not start again where it was stopped.
#[test]
fn a_run_admitted_as_its_margin_gave_way_keeps_the_room_it_had_as_its_estimate() {
    let queue = AgentQueue::default();
    let (admission, _) = admitted_command(&queue, 26 * GIB, GIB);
    queue.limit_to_room(&[(admission.id(), 21 * GIB)]);
    assert_eq!(admission.kept().estimate, Some(21 * GIB));

    let (roomy, _) = admitted_command(&queue, 8 * GIB, GIB);
    queue.limit_to_room(&[(roomy.id(), 21 * GIB)]);
    assert_eq!(roomy.kept().estimate, Some(8 * GIB));
}

#[test]
fn a_running_command_pushes_only_what_stays_in_ram_to_swap() {
    let queue = AgentQueue::default();
    let (admission, _) = admitted_command(&queue, 8 * GIB, 0);
    // Its working set counts what it swapped out already.
    admission.using(8 * GIB, 4 * GIB);
    let hold = |resident, pausable| Some(CommandHold { resident, pausable });
    assert_eq!(queue.measured_hold(&admission.id()), hold(4 * GIB, true));
    assert!(queue.pause_measured(&admission.id(), "higher-ranked work"));
    admission.reclaimed(GIB, 7 * GIB);
    assert_eq!(queue.measured_hold(&admission.id()), hold(GIB, false));
}

#[test]
fn only_pauses_that_lasted_the_limit_expire() {
    let start = Instant::now();
    let limit = Duration::from_secs(600);
    let paused = [(1, start), (2, start + Duration::from_secs(300))];
    let at = |seconds| start + Duration::from_secs(seconds);
    assert!(expired_pauses(&paused, at(599), limit).is_empty());
    assert_eq!(expired_pauses(&paused, at(600), limit), [1]);
    assert_eq!(expired_pauses(&paused, at(900), limit), [1, 2]);
}

#[test]
fn a_command_paused_past_the_limit_stops() {
    let queue = AgentQueue::default();
    let (admission, _) = admitted_command(&queue, 8 * GIB, 6 * GIB);
    let id = admission.id();
    assert!(queue.pause_measured(&id, "higher-ranked work"));
    // Still reclaiming, it is paused all the same, which the dispatcher
    // finds work in.
    assert!(queue.any_paused());
    let limit = Duration::from_secs(600);
    let pauses = queue.long_pauses(Instant::now(), limit);
    assert!(queue.end_pauses(pauses, "too long").is_empty());
    let later = Instant::now() + limit;
    let pauses = queue.long_pauses(later, limit);
    assert_eq!(queue.end_pauses(pauses, "too long"), [id]);
}

#[test]
fn a_displacement_waits_for_the_idle_sweep_whatever_later_passes_find() {
    let queue = AgentQueue::default();
    let (job, review) = (QueueEntryId::from("job"), QueueEntryId::from("review"));
    assert!(!queue.any_displaced(), "an idle sweep claims no gate");
    queue.displace_agents([(ExecutionId::from("idle"), vec![job.clone()])].into());
    assert!(queue.any_displaced());
    // The next pass, which admitted the job, displaces nothing; the one
    // after displaces the agent again for a review.
    queue.displace_agents(Default::default());
    queue.displace_agents([(ExecutionId::from("idle"), vec![review.clone()])].into());
    // Granting the job, whose entry its start may consume, keeps it a
    // claimant; an entry that displaced nothing is no claimant.
    queue.claims_admitted(&[job.clone(), "other".into()]);
    let seen = queue.displaced_agents();
    let passes = vec![vec![job.clone()], vec![review]];
    assert_eq!(seen.agents.get(&ExecutionId::from("idle")), Some(&passes));
    assert_eq!(seen.admitted, [job].into());
    // A sweep that failed acknowledges nothing, so the next reads it all.
    assert_eq!(queue.displaced_agents(), seen);
    queue.acknowledge_displaced(&seen);
    assert_eq!(queue.displaced_agents(), Displaced::default());
    assert!(!queue.any_displaced());
}

#[test]
fn a_sweep_acknowledges_only_the_displacements_it_read() {
    let queue = AgentQueue::default();
    let (job, review) = (QueueEntryId::from("job"), QueueEntryId::from("review"));
    let idle = ExecutionId::from("idle");
    queue.displace_agents([(idle.clone(), vec![job.clone()])].into());
    queue.claims_admitted(std::slice::from_ref(&job));
    let seen = queue.displaced_agents();
    // A pass displaces the agent again, for the job and a review, while
    // the sweep acts.
    queue.displace_agents([(idle.clone(), vec![job.clone(), review.clone()])].into());
    queue.acknowledge_displaced(&seen);
    let left = queue.displaced_agents();
    assert_eq!(
        left.agents.get(&idle),
        Some(&vec![vec![job.clone(), review]])
    );
    assert_eq!(left.admitted, [job].into(), "the later pass names the job");
}

#[test]
fn a_pause_leaves_its_reclaim_only_on_the_report() {
    let since = Instant::now();
    let reclaiming = PauseState::Reclaiming { since };
    assert!(reclaiming.paused());
    assert_eq!(reclaiming.reclaimed(), PauseState::Paused { since });
    assert_eq!(reclaiming.since(), Some(since));
    // A report without a pause changes nothing.
    assert_eq!(PauseState::Running.reclaimed(), PauseState::Running);
    assert!(!PauseState::Running.paused());
}

#[test]
fn disk_emergency_stops_running_seeds_and_holds_waiting_seeds() {
    let queue = AgentQueue::default();
    let seed = Measured {
        kind: MeasuredKind::SeedBuild("task".into()),
        estimate: None,
        per_job: None,
    };
    let repo = "repo".into();
    let (sent, received) = std::sync::mpsc::channel();
    let running = queue.request_measured(&repo, None, seed.clone(), false, move |_| {
        sent.send(()).unwrap()
    });
    let waiting =
        queue.request_measured(&repo, None, seed, false, |_| panic!("waiting seed stopped"));
    running.admit_now();
    queue.stop_for_disk_space();
    received.try_recv().unwrap();
    assert_eq!(queue.admit_oneshot(&waiting.id()), Some(false));
    queue.end_disk_emergency();
    assert_eq!(queue.admit_oneshot(&waiting.id()), Some(true));
}

/// The stop order ranks no running CI job, so the queue keeps the band each
/// started in until it ends, for its jobs' grants.
#[test]
fn a_running_ci_job_keeps_the_band_it_started_in_until_it_ends() {
    use crate::queue::concurrency::Build;
    use shoal_protocol::{
        priority::Priority,
        rank::{Band, Tier},
    };
    let queue = AgentQueue::default();
    let band = Band::Ranked {
        priority: Priority::NORMAL,
        tier: Tier::Checking,
    };
    let space: SpaceId = "ci".into();
    queue.rank_granted_jobs([(space.clone(), band)]);
    assert_eq!(
        queue.running_job_bands(),
        HashMap::from([(Build::Job(space.clone()), band)])
    );
    queue.job_ended(&space);
    assert!(queue.running_job_bands().is_empty());
}
