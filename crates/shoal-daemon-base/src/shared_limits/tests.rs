use super::*;
use shoal_protocol::hub::upstream_limits::LimitsReport;

fn machine(id: &str) -> MachineLimits {
    MachineLimits {
        machine: MemberId::from(id),
        name: id.to_owned(),
        report: LimitsReport::default(),
    }
}

fn machines(shared: &SharedLimits) -> Vec<String> {
    (shared.elsewhere().borrow().keys())
        .map(|id| id.as_str().to_owned())
        .collect()
}

#[test]
fn a_whole_report_replaces_every_machine_and_a_drop_removes_one() {
    let shared = SharedLimits::default();
    shared.take(LimitNews::Machine(machine("old")));
    shared.take(LimitNews::Whole(vec![machine("a"), machine("b")]));
    assert_eq!(machines(&shared), ["a", "b"]);
    shared.take(LimitNews::Dropped {
        machine: MemberId::from("a"),
    });
    assert_eq!(machines(&shared), ["b"]);
}

#[test]
fn leaving_the_hub_forgets_every_other_machine() {
    let shared = SharedLimits::default();
    shared.take(LimitNews::Whole(vec![machine("a")]));
    shared.forget_others();
    assert_eq!(machines(&shared), Vec::<String>::new());
}

#[test]
fn an_unchanged_report_tells_nobody() {
    let shared = SharedLimits::default();
    let mut reports = shared.reports();
    reports.borrow_and_update();
    shared.report(LimitsReport::default());
    assert!(!reports.has_changed().unwrap());
}
