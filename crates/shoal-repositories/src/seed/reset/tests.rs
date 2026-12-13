use super::*;

fn plan(bytes: u64) -> Planned {
    Planned {
        workspace: None,
        report: OutputCleanup {
            id: bytes.to_string().into(),
            space: bytes.to_string().into(),
            outcome: OutputOutcome::Reset { bytes },
        },
    }
}

#[test]
fn automatic_resets_start_at_one_gib_and_take_the_largest_first() {
    let gib = 1 << 30;
    let mut plans = [plan(gib - 1), plan(gib), plan(2 * gib)];
    order(&mut plans, false);
    assert_eq!(plans[0].report.id.as_str(), (2 * gib).to_string());
    assert_eq!(plans[1].report.id.as_str(), gib.to_string());
    assert!(
        matches!(
            plans[2].report.outcome,
            OutputOutcome::Skipped(Skip::NothingToGain)
        ),
        "{:?}",
        plans[2].report
    );
}

#[test]
fn a_named_workspace_can_recover_missing_outputs() {
    let mut plans = [plan(0)];
    order(&mut plans, true);
    assert!(
        matches!(plans[0].report.outcome, OutputOutcome::Reset { bytes: 0 }),
        "{:?}",
        plans[0].report
    );
}

#[test]
fn disk_resets_stop_at_the_target_even_with_more_to_gain() {
    let mut plans = [plan(1 << 30), plan(3 << 30)];
    order(&mut plans, false);
    let mut plans = plans.into_iter();
    let target = 20 << 30;
    let first = disk::next(&mut plans, target - 1, target).unwrap();
    assert_eq!(first.report.id.as_str(), (3u64 << 30).to_string());
    assert!(disk::next(&mut plans, target, target).is_none());
    assert_eq!(plans.len(), 1);
}
