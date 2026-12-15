use shoal_protocol::runs::{CommandKey, Estimate, EstimateSource};

use super::super::MeasuredKind;
use super::*;

const GIB: u64 = 1 << 30;

#[test]
fn a_running_build_reserves_what_admission_counts_it_at_under_the_machines_cap() {
    let queue = AgentQueue::default();
    let measured = Measured {
        kind: MeasuredKind::Command(CommandKey::Named("build".into())),
        estimate: Some(Estimate {
            memory: 16 * GIB,
            source: EstimateSource::Own,
            margin: None,
            duration: None,
        }),
        per_job: None,
    };
    let repository: RepositoryId = "repo".into();
    let admission = queue.request_measured(&repository, None, measured, false, |_| {});
    admission.admit_now();
    admission.using(GIB, 0);
    queue.keep_cap(MachineCap::at(4 * GIB));
    let [running] = queue.running_oneshots().try_into().ok().unwrap();
    assert_eq!(running.reservation.holds, ByteCount(GIB));
    assert_eq!(running.reservation.reserves, ByteCount(3 * GIB));
    assert_eq!(running.reservation.predicted_from, None);
}
