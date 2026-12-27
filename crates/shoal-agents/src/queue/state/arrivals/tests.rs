use super::*;
use crate::queue::state::{ArrivesAs, Measured};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::time::UnixTime;

fn test_command() -> CommandKey {
    CommandKey::Named("test".into())
}

fn space() -> SpaceId {
    "space".into()
}

/// A request of `shoal run test` in `space`, after queue entry 7, which
/// registers as `execution`.
fn command_run<'a>(queue: &'a AgentQueue, execution: &str) -> super::super::OneShotAdmission<'a> {
    let serving = Serving {
        space: space(),
        queued_after: 7,
    };
    let repository: RepositoryId = "repo".into();
    let admission = queue.request_measured(&repository, Some(serving), measured(), false, |_| {});
    admission.runs_as(Some(RunProcesses::Execution(execution.into())));
    admission
}

/// The run after the stop of a run that waited at `place`, which registers
/// as `execution`.
fn run_in_place<'a>(
    queue: &'a AgentQueue,
    place: Place,
    execution: &str,
) -> super::super::OneShotAdmission<'a> {
    let repository: RepositoryId = "repo".into();
    let asked = (true, ArrivesAs::Again(place.arrival));
    let admission = queue.request_arrived(&repository, place.serving, measured(), asked, |_| {});
    admission.runs_as(Some(RunProcesses::Execution(execution.into())));
    admission
}

fn measured() -> Measured {
    Measured {
        kind: MeasuredKind::Command(test_command()),
        estimate: None,
        per_job: None,
        needs: Default::default(),
        exclusive: Vec::new(),
    }
}

fn place_of(queue: &AgentQueue, execution: &str) -> Option<(i64, Arrival)> {
    let place = queue.place_of(&execution.into(), &space(), &test_command())?;
    Some((place.serving.queued_after, place.arrival))
}

#[test]
fn a_stopped_run_s_place_is_found_before_and_after_its_admission_ends() {
    let queue = AgentQueue::default();
    let stopped = command_run(&queue, "first");
    let first = Arrival {
        number: 0,
        requested_at: queue.waiting_oneshots()[0].requested_at,
    };

    let ending = place_of(&queue, "first");
    drop(stopped);
    let ended = place_of(&queue, "first");

    assert_eq!(ending, Some((7, first)));
    assert_eq!(ended, Some((7, first)));
    assert_eq!(place_of(&queue, "first"), None, "taken once");
}

#[test]
fn a_command_keeps_its_first_place_through_each_stop() {
    let queue = AgentQueue::default();
    drop(command_run(&queue, "first"));
    let later = command_run(&queue, "later");
    let first = queue.place_of(&"first".into(), &space(), &test_command());
    let first = first.expect("the first run's place");
    let arrival = first.arrival;

    drop(run_in_place(&queue, first, "second"));
    let second = queue.place_of(&"second".into(), &space(), &test_command());
    let second = second.expect("the second run's place");
    let third = run_in_place(&queue, second.clone(), "third");

    assert_eq!((second.serving.queued_after, second.arrival), (7, arrival));
    let waiting: Vec<_> = (queue.waiting_oneshots().into_iter())
        .map(|run| run.id)
        .collect();
    assert_eq!(waiting, [third.id(), later.id()]);
    assert_eq!(
        queue.waiting_oneshots()[0].requested_at,
        arrival.requested_at
    );
}

#[test]
fn only_the_same_command_in_the_same_space_takes_a_stopped_run_s_place() {
    let queue = AgentQueue::default();
    drop(command_run(&queue, "first"));
    let execution = "first".into();

    let elsewhere = queue.place_of(&execution, &"other".into(), &test_command());
    let other_command = CommandKey::Named("lint".into());
    let other = queue.place_of(&execution, &space(), &other_command);

    assert!(elsewhere.is_none());
    assert!(other.is_none());
    assert!(place_of(&queue, "first").is_some(), "kept for its own run");
}

#[test]
fn a_place_is_forgotten_once_kept_for_its_limit() {
    let queue = AgentQueue::default();
    let first = command_run(&queue, "first");
    let later = command_run(&queue, "later");
    let ended = Instant::now();
    {
        let mut oneshots = queue.oneshots.lock().unwrap();
        let first = oneshots.runs.remove(&first.number).unwrap();
        let later = oneshots.runs.remove(&later.number).unwrap();
        oneshots.arrivals.keep(&first, ended);
        oneshots.arrivals.keep(&later, ended + KEPT_FOR);
    }

    assert!(place_of(&queue, "first").is_none());
    assert!(place_of(&queue, "later").is_some());
}

#[test]
fn a_place_past_its_limit_is_not_taken_though_nothing_else_ended() {
    let queue = AgentQueue::default();
    let first = command_run(&queue, "first");
    let ended = Instant::now();
    let mut oneshots = queue.oneshots.lock().unwrap();
    let run = oneshots.runs.remove(&first.number).unwrap();
    oneshots.arrivals.keep(&run, ended);
    let ran = (&space(), &test_command());

    let late = oneshots
        .arrivals
        .take(&"first".into(), ran, ended + KEPT_FOR);
    let after = oneshots.arrivals.take(&"first".into(), ran, ended);

    assert!(late.is_none());
    assert!(after.is_none(), "forgotten once past its limit");
}

#[test]
fn a_command_that_asks_again_waits_by_when_it_first_asked() {
    let queue = AgentQueue::default();
    let now = UnixTime::now();
    let earlier = UnixTime::from_seconds(now.seconds() - 600);
    let ahead = UnixTime::from_seconds(now.seconds() + 600);
    let ask = |asked| {
        let serving = Serving {
            space: space(),
            queued_after: 7,
        };
        queue.request_arrived(&"repo".into(), serving, measured(), (false, asked), |_| {})
    };
    let _new = ask(ArrivesAs::New);
    let _again = ask(ArrivesAs::At(earlier));
    let _clock_ahead = ask(ArrivesAs::At(ahead));
    let waiting = queue.waiting_oneshots();
    let ids: Vec<&str> = waiting.iter().map(|run| run.id.as_str()).collect();
    assert_eq!(ids, ["oneshot:1", "oneshot:0", "oneshot:2"]);
    assert_eq!(waiting[0].requested_at, earlier);
    assert!(waiting[2].requested_at < ahead);
}
