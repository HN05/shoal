use shoal_protocol::runs::{CommandKey, Estimate, EstimateSource};

use super::super::MeasuredKind;
use super::*;

const GIB: u64 = 1 << 30;

/// A running command estimated at `estimate` bytes, holding 1 GiB.
fn running<'a>(queue: &'a AgentQueue, estimate: Option<u64>) -> super::super::OneShotAdmission<'a> {
    let measured = Measured {
        kind: MeasuredKind::Command(CommandKey::Named("build".into())),
        estimate: estimate.map(|memory| Estimate {
            memory,
            source: EstimateSource::Own,
            margin: None,
            duration: None,
        }),
        per_job: None,
        needs: Default::default(),
        exclusive: Vec::new(),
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
    assert_eq!(running.reservation.predicted_from, None);
}

#[test]
fn a_running_build_without_an_estimate_reserves_an_agents_start_beyond_the_cap() {
    let queue = AgentQueue::default();
    let _admission = running(&queue, None);
    queue.keep_counting(counting(Some(GIB)));
    assert_eq!(reserves(&queue), GIB);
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
