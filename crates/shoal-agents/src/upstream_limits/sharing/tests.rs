use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::member_ids::MemberId;
use shoal_protocol::executions::{AccountFingerprint, ServiceLimit, UpstreamAccount};
use shoal_protocol::hub::upstream_limits::{LiftedBy, MachineLimits};

use super::*;
use crate::upstream_limits::probes::PROBE_EVERY;
use crate::upstream_limits::standing::Limits;

fn gateway(model: &str) -> Key {
    Key {
        route: Route::Account(UpstreamAccount {
            upstream: "https://gateway".into(),
            account: AccountFingerprint::of_digest("a1".into()),
        }),
        model: Some(model.into()),
    }
}

fn at(seconds: i64) -> UnixTime {
    UnixTime::from_seconds(seconds)
}

fn limit(reported: i64, until: i64) -> ReportedLimit {
    ReportedLimit {
        limit: ServiceLimit::RateLimited,
        until: at(until),
        reported: at(reported),
        api: None,
    }
}

fn lift(seconds: i64) -> ReportedLift {
    ReportedLift {
        at: at(seconds),
        by: LiftedBy::Probe,
    }
}

/// What the hub tells of `fedora`, which reports `reports` of glm-5.3.
fn fedora(
    limit: Option<ReportedLimit>,
    lift: Option<ReportedLift>,
    probed: Option<i64>,
) -> HashMap<Key, Merged> {
    let report = KeyReport {
        key: gateway("glm-5.3").shared().unwrap(),
        limit,
        lift,
        probed: probed.map(at),
    };
    let machine = MachineLimits {
        machine: MemberId::from("m1"),
        name: "fedora".into(),
        report: LimitsReport { keys: vec![report] },
    };
    elsewhere(&Elsewhere::from([(machine.machine.clone(), machine)]))
}

/// Limits whose own proxy met glm-5.3's limit, ending at `until`, at
/// `reported`.
fn met_here(reported: i64, until: i64) -> Limits {
    let mut limits = Limits::default();
    let met = Met {
        limit: ServiceLimit::RateLimited,
        until: at(until),
        api: None,
    };
    let execution = ExecutionId::from("e");
    limits.keep(&execution, None, gateway("glm-5.3"), met, at(reported));
    limits
}

#[test]
fn another_machines_limit_stands_here_named_by_its_machine() {
    let mut limits = Limits::default();
    let taken = limits.take_elsewhere(fedora(Some(limit(100, 5_000)), None, None), at(200));
    assert_eq!(taken.limits.len(), 1);
    let standing = limits
        .standing(at(200))
        .remove(&gateway("glm-5.3"))
        .unwrap();
    assert_eq!(
        (standing.by.as_deref(), standing.met.until),
        (Some("fedora"), at(5_000))
    );
}

#[test]
fn a_lift_found_here_after_another_machines_limit_lifts_it() {
    let mut limits = Limits::default();
    limits.take_elsewhere(fedora(Some(limit(100, 5_000)), None, None), at(200));
    let answered = ReportedLift {
        at: at(300),
        by: LiftedBy::Answer,
    };
    limits.lift(&gateway("glm-5.3"), Some(answered), at(300));
    assert!(limits.standing(at(300)).is_empty());
    let report = limits.report(at(300));
    assert_eq!(report.keys[0].lift, Some(answered));
}

#[test]
fn an_answer_with_no_limit_standing_reports_no_lift() {
    let mut limits = Limits::default();
    let answered = ReportedLift {
        at: at(300),
        by: LiftedBy::Answer,
    };
    limits.lift(&gateway("glm-5.3"), Some(answered), at(300));
    assert_eq!(limits.report(at(300)), LimitsReport::default());
}

#[test]
fn another_machines_lift_lifts_a_limit_met_here_before_it() {
    let mut limits = met_here(100, 5_000);
    let taken = limits.take_elsewhere(fedora(None, Some(lift(150)), None), at(200));
    let lifted: Vec<_> = taken
        .lifts
        .iter()
        .map(|(key, heard)| (key, heard.machine.as_str()))
        .collect();
    assert_eq!(lifted, [(&gateway("glm-5.3"), "fedora")]);
}

#[test]
fn another_machines_lift_leaves_a_limit_met_here_after_it() {
    let mut limits = met_here(200, 5_000);
    let taken = limits.take_elsewhere(fedora(None, Some(lift(150)), None), at(250));
    assert_eq!(taken.lifts, []);
}

#[test]
fn news_already_taken_brings_nothing_again() {
    let mut limits = Limits::default();
    let news = || fedora(Some(limit(100, 5_000)), Some(lift(50)), None);
    limits.take_elsewhere(news(), at(200));
    assert_eq!(limits.take_elsewhere(news(), at(210)), Taken::default());
}

#[test]
fn the_newer_of_a_limit_here_and_another_machines_stands() {
    let mut limits = met_here(100, 5_000);
    limits.take_elsewhere(fedora(Some(limit(150, 3_000)), None, None), at(200));
    let standing = limits
        .standing(at(200))
        .remove(&gateway("glm-5.3"))
        .unwrap();
    assert_eq!(
        (standing.by.as_deref(), standing.met.until),
        (Some("fedora"), at(3_000))
    );
}

#[test]
fn a_report_carries_the_limit_met_here_and_the_last_probe() {
    let mut limits = met_here(100, 5_000);
    limits.refused(&gateway("glm-5.3"), at(100), None);
    limits.probed(&gateway("glm-5.3"), at(700));
    let report = limits.report(at(800));
    let reported = &report.keys[0];
    assert_eq!(
        (reported.limit.clone(), reported.probed),
        (Some(limit(100, 5_000)), Some(at(700)))
    );
}

#[test]
fn a_limit_of_an_agents_own_login_stays_on_its_machine() {
    let mut limits = Limits::default();
    let own = Key {
        route: Route::Tool("claude".into()),
        model: Some("opus".into()),
    };
    let met = Met {
        limit: ServiceLimit::RateLimited,
        until: at(5_000),
        api: None,
    };
    limits.keep(&ExecutionId::from("e"), None, own, met, at(100));
    assert_eq!(limits.report(at(200)), LimitsReport::default());
}

#[test]
fn a_probe_another_machine_sent_puts_off_this_machines_probe() {
    let mut limits = met_here(100, 50_000);
    let key = gateway("glm-5.3");
    limits.refused(&key, at(100), None);
    limits.choose_probe_requests(HashMap::from([(key.clone(), ExecutionId::from("e"))]));
    let met = limits.standing(at(100)).remove(&key).unwrap().met;
    let alone = limits.next_probe(&key, &met).unwrap();
    assert_eq!(alone, at(100) + PROBE_EVERY);
    limits.take_elsewhere(fedora(None, None, Some(650)), at(700));
    let next = limits.next_probe(&key, &met).unwrap();
    assert_eq!(next, at(650) + PROBE_EVERY);
}

#[test]
fn a_lift_goes_once_no_other_machines_limit_of_its_key_ends_later() {
    let mut limits = Limits::default();
    limits.take_elsewhere(fedora(Some(limit(100, 1_000)), None, None), at(200));
    limits.lift(&gateway("glm-5.3"), Some(lift(300)), at(300));
    limits.forget_lapsed(at(900));
    assert!(limits.report(at(900)).keys[0].lift.is_some());
    limits.forget_lapsed(at(1_000));
    assert_eq!(limits.report(at(1_000)), LimitsReport::default());
}
