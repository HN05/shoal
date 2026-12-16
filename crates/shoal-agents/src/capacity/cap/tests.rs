use super::*;
use crate::capacity::Agents;
use shoal_protocol::runs::{EstimateSource, Margin};

const GIB: u64 = 1 << 30;

#[test]
fn a_build_above_the_machine_counts_at_it_its_margin_first() {
    let cap = MachineCap::at(51 * GIB);

    assert_eq!(cap.split((122 * GIB, 108 * GIB)), (51 * GIB, 37 * GIB));
    assert_eq!(cap.split((60 * GIB, 5 * GIB)), (51 * GIB, 0));
    assert_eq!(cap.split((40 * GIB, 5 * GIB)), (40 * GIB, 5 * GIB));
    assert_eq!(MachineCap::default().split((122 * GIB, 0)), (122 * GIB, 0));
}

#[test]
fn a_capped_estimate_keeps_its_central_prediction_and_sources() {
    let estimate = Estimate {
        memory: 122 * GIB,
        source: EstimateSource::Own,
        margin: Some(Margin {
            memory: 108 * GIB,
            errors: EstimateSource::Family,
        }),
        duration: None,
    };

    let capped = MachineCap::at(51 * GIB).estimate(estimate);

    assert_eq!(capped.memory, 51 * GIB);
    assert_eq!(capped.central(), estimate.central());
    assert_eq!(
        capped.margin.map(|margin| margin.errors),
        Some(EstimateSource::Family)
    );
}

#[test]
fn a_running_build_above_the_machine_reserves_no_more_than_it() {
    let cap = MachineCap::at(51 * GIB);
    let command = Activity::Measured {
        expected: Some(122 * GIB),
        margin: 108 * GIB,
        using: 10 * GIB,
    };
    let job = Activity::Job {
        age: std::time::Duration::ZERO,
        cost: JobCost::counted_at(122 * GIB),
        memory: Some(10 * GIB),
        outlasting: Some(0),
    };

    let agents = Agents::count([cap.activity(command), cap.activity(job)]);

    // The command has 41 GiB left, 37 GiB of it its margin's.
    assert_eq!(agents.command_reservation, 4 * GIB);
    assert_eq!(agents.margin_reserve, 37 * GIB);
    assert_eq!(agents.job_reservation, 41 * GIB);
    assert_eq!(agents.margins, 37 * GIB);
}
