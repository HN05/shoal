use super::*;
use shoal_protocol::rank::Dependency;
use shoal_schedule::dependencies::{
    Look,
    cases::{build_lock, look, sighting},
};
use shoal_schedule::snapshot::CommandRef;

/// A command of `expected` bytes predicted to take `takes`, admitted and
/// holding `using` bytes.
fn timed_command(
    queue: &AgentQueue,
    expected: u64,
    using: u64,
    takes: Duration,
) -> OneShotAdmission<'_> {
    let estimate = shoal_protocol::runs::Estimate {
        memory: expected,
        source: shoal_protocol::runs::EstimateSource::Own,
        margin: None,
        duration: Some(shoal_protocol::runs::ExpectedDuration {
            seconds: takes.as_secs(),
            margin: 0,
            source: shoal_protocol::runs::EstimateSource::Own,
            errors: shoal_protocol::runs::EstimateSource::Own,
        }),
    };
    let measured = Measured {
        kind: MeasuredKind::Command(CommandKey::Named("lint".into())),
        estimate: Some(estimate),
        per_job: None,
        needs: Default::default(),
        exclusive: Vec::new(),
    };
    let serving = Serving {
        space: "space".into(),
        queued_after: 0,
    };
    let repository: RepositoryId = "repo".into();
    let admission = queue.request_measured(&repository, Some(serving), measured, false, |_| {});
    admission.admit_now();
    admission.using(using, 0);
    admission
}

/// `waiter` blocks on a lock `holder` holds.
fn blocked(waiter: &OneShotAdmission<'_>, holder: &OneShotAdmission<'_>) -> Look {
    let (waiter, holder) = (waiter.id().to_string(), holder.id().to_string());
    look(&[sighting(&waiter, &holder, build_lock())], &[], &[])
}

#[test]
fn a_command_blocked_on_a_paused_holder_gives_way_and_ranks_the_holder() {
    let queue = AgentQueue::default();
    let (holder, _) = admitted_command(&queue, 8 * GIB, 6 * GIB);
    let (waiter, _) = admitted_command(&queue, 4 * GIB, GIB);
    assert!(queue.pause_measured(&holder.id(), "higher-ranked work"));
    holder.reclaimed(GIB, 5 * GIB);
    queue.take_command_look(&blocked(&waiter, &holder), Instant::now());

    assert_eq!(queue.yielding_commands(), [waiter.id()].into());
    let named = |id: QueueEntryId| CommandRef {
        id,
        space: Some("space".into()),
        label: "shoal run test".into(),
    };
    let waits = queue.command_waits();
    let [wait] = waits.as_slice() else {
        panic!("one wait carries rank: {waits:?}");
    };
    assert_eq!(wait.waiter, named(waiter.id()));
    assert_eq!(wait.holder, named(holder.id()));
    assert_eq!(wait.dependency, Dependency::Lock);
}

#[test]
fn a_command_blocked_on_a_running_holder_keeps_its_memory() {
    let queue = AgentQueue::default();
    let (holder, _) = admitted_command(&queue, 8 * GIB, 6 * GIB);
    let (waiter, _) = admitted_command(&queue, 4 * GIB, GIB);
    queue.take_command_look(&blocked(&waiter, &holder), Instant::now());
    assert!(queue.yielding_commands().is_empty());
    assert_eq!(queue.command_waits().len(), 1);
}

#[test]
fn a_waiter_s_further_demand_waits_until_its_holder_is_predicted_to_end() {
    let queue = AgentQueue::default();
    let holder = timed_command(&queue, 8 * GIB, 6 * GIB, Duration::from_secs(120));
    let waiter = timed_command(&queue, 4 * GIB, GIB, Duration::from_secs(600));
    let usage = |queue: &AgentQueue| {
        let runs = queue.running_measured();
        let run = runs.iter().find(|run| run.id == waiter.id()).unwrap();
        (run.usage().at(0), run.usage().at(20))
    };
    assert_eq!(usage(&queue), (4 * GIB, 4 * GIB));
    queue.take_command_look(&blocked(&waiter, &holder), Instant::now());
    assert_eq!(usage(&queue), (GIB, 4 * GIB));
    // Once the lock clears, it counts at its estimate again.
    queue.take_command_look(&Look::default(), Instant::now());
    assert_eq!(usage(&queue), (4 * GIB, 4 * GIB));
}

#[test]
fn a_wait_ends_with_its_holder() {
    let queue = AgentQueue::default();
    let (holder, _) = admitted_command(&queue, 8 * GIB, 6 * GIB);
    let (waiter, _) = admitted_command(&queue, 4 * GIB, GIB);
    queue.take_command_look(&blocked(&waiter, &holder), Instant::now());
    let id = holder.id();
    drop(holder);
    assert!(
        !queue
            .admitted_commands()
            .iter()
            .any(|command| command.id == id)
    );
    assert!(queue.command_waits().is_empty());
    // At once, not only at the next look.
    assert!(queue.command_waits.lock().unwrap().waits().is_empty());
}
