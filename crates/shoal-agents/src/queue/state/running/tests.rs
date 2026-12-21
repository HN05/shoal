use shoal_protocol::{
    model::CountedAt,
    runs::{CommandKey, Estimate, EstimateSource, ExpectedDuration},
};

use super::super::MeasuredKind;
use super::*;

const GIB: u64 = 1 << 30;

/// A running command estimated at `estimate` bytes, holding 1 GiB.
fn running<'a>(queue: &'a AgentQueue, estimate: Option<u64>) -> super::super::OneShotAdmission<'a> {
    timed(queue, estimate.map(|memory| (memory, None)))
}

/// A running command estimated at `estimate` bytes and to take its
/// seconds, holding 1 GiB.
fn timed<'a>(
    queue: &'a AgentQueue,
    estimate: Option<(u64, Option<u64>)>,
) -> super::super::OneShotAdmission<'a> {
    let measured = Measured {
        kind: MeasuredKind::Command(CommandKey::Named("build".into())),
        estimate: estimate.map(|(memory, seconds)| Estimate {
            memory,
            source: EstimateSource::Own,
            margin: None,
            duration: seconds.map(|seconds| ExpectedDuration {
                seconds,
                margin: 0,
                source: EstimateSource::Own,
                errors: EstimateSource::Own,
            }),
        }),
        per_job: None,
    };
    let repository: RepositoryId = "repo".into();
    let admission = queue.request_measured(&repository, None, measured, false, |_| {});
    admission.admit_now();
    admission.using(GIB, 0);
    admission
}

fn counting(cap: Option<u64>) -> Counting {
    Counting {
        cap: cap.map_or_else(MachineCap::default, MachineCap::at),
        unestimated: 2 * GIB,
    }
}

fn reserves(queue: &AgentQueue) -> u64 {
    let [running] = queue.running_oneshots().try_into().ok().unwrap();
    running.reservation.reserves.0
}

#[test]
fn a_running_build_reserves_what_admission_counts_it_at_under_the_machines_cap() {
    let queue = AgentQueue::default();
    let _admission = running(&queue, Some(16 * GIB));
    queue.keep_counting(counting(Some(4 * GIB)));
    let [running] = queue.running_oneshots().try_into().ok().unwrap();
    assert_eq!(running.reservation.holds, ByteCount(GIB));
    assert_eq!(running.reservation.reserves, ByteCount(3 * GIB));
    assert_eq!(running.reservation.counted_at, CountedAt::Estimate);
}

#[test]
fn a_running_build_without_an_estimate_reserves_an_agents_start_beyond_the_cap() {
    let queue = AgentQueue::default();
    let _admission = running(&queue, None);
    queue.keep_counting(counting(Some(GIB)));
    let [running] = queue.running_oneshots().try_into().ok().unwrap();
    assert_eq!(running.reservation.reserves, ByteCount(GIB));
    assert_eq!(running.reservation.counted_at, CountedAt::AgentStart);
}

#[test]
fn a_paused_build_reserves_nothing() {
    let queue = AgentQueue::default();
    let admission = running(&queue, Some(16 * GIB));
    admission.pauses_with(|_| {});
    assert!(queue.pause_measured(&admission.id(), "for a test"));
    queue.keep_counting(counting(None));
    assert_eq!(reserves(&queue), 0);
}

fn end(queue: &AgentQueue, now: UnixTime) -> Option<PredictedEnd> {
    let [running] = queue.running_oneshots().try_into().ok().unwrap();
    running.end(now)
}

#[test]
fn a_running_build_ends_within_its_expected_duration() {
    let queue = AgentQueue::default();
    let _admission = timed(&queue, Some((GIB, Some(3600))));
    let now = UnixTime::now();
    let end = end(&queue, now);
    assert!(
        matches!(end, Some(PredictedEnd::By { at }) if at > now && at <= now + Duration::from_secs(3600)),
        "{end:?}"
    );
}

#[test]
fn a_build_of_unknown_length_has_no_predicted_end() {
    let queue = AgentQueue::default();
    let _unknown = timed(&queue, Some((GIB, None)));
    assert_eq!(end(&queue, UnixTime::now()), None);
}

#[test]
fn a_paused_build_reads_as_paused_rather_than_ending() {
    let queue = AgentQueue::default();
    let paused = timed(&queue, Some((GIB, Some(3600))));
    paused.pauses_with(|_| {});
    assert!(queue.pause_measured(&paused.id(), "for a test"));
    assert_eq!(end(&queue, UnixTime::now()), Some(PredictedEnd::Paused));
}
