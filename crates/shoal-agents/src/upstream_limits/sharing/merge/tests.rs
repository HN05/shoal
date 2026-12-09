use proptest::prelude::*;
use shoal_core::test_support::properties::config;
use shoal_protocol::executions::{ServiceLimit, UpstreamApi};
use shoal_protocol::hub::upstream_limits::LiftedBy;

use super::*;

fn time() -> impl Strategy<Value = UnixTime> {
    (0i64..20).prop_map(UnixTime::from_seconds)
}

fn limit() -> impl Strategy<Value = ReportedLimit> {
    let kind = prop_oneof![
        Just(ServiceLimit::RateLimited),
        Just(ServiceLimit::Exhausted)
    ];
    let api = prop_oneof![
        Just(None),
        Just(Some(UpstreamApi::AnthropicMessages)),
        Just(Some(UpstreamApi::OpenAiResponses)),
    ];
    (kind, time(), time(), api).prop_map(|(limit, until, reported, api)| ReportedLimit {
        limit,
        until,
        reported,
        api,
    })
}

fn lift() -> impl Strategy<Value = ReportedLift> {
    let by = prop_oneof![Just(LiftedBy::Probe), Just(LiftedBy::Answer)];
    (time(), by).prop_map(|(at, by)| ReportedLift { at, by })
}

/// A machine's report of a key, from one of a few machines, so that
/// reports of the same machine and the same time meet.
fn report() -> impl Strategy<Value = Merged> {
    let machine = prop_oneof![Just("a"), Just("b"), Just("c")];
    let probed = proptest::option::of(time());
    let parts = (proptest::option::of(limit()), proptest::option::of(lift()));
    (machine, parts, probed)
        .prop_map(|(machine, (limit, lift), probed)| Merged::of(machine, limit, lift, probed))
}

proptest! {
    #![proptest_config(config())]

    #[test]
    fn the_order_of_two_reports_never_matters(a in report(), b in report()) {
        prop_assert_eq!(a.clone().join(b.clone()), b.join(a));
    }

    #[test]
    fn a_report_taken_again_changes_nothing(a in report(), b in report()) {
        let joined = a.clone().join(b);
        prop_assert_eq!(joined.clone().join(a), joined);
    }

    #[test]
    fn reports_group_any_way(a in report(), b in report(), c in report()) {
        let left = a.clone().join(b.clone()).join(c.clone());
        prop_assert_eq!(left, a.join(b.join(c)));
    }

    #[test]
    fn no_limit_stands_that_a_lift_came_after(
        reports in proptest::collection::vec(report(), 1..6),
        now in time(),
    ) {
        let merged = (reports.iter().cloned()).fold(Merged::default(), Merged::join);
        if let Some(standing) = merged.standing(now) {
            for lift in reports.iter().filter_map(|report| report.lift.as_ref()) {
                prop_assert!(lift.value.at < standing.value.reported);
            }
            prop_assert!(standing.value.until > now);
        }
    }
}

#[test]
fn a_newer_limit_replaces_an_older_one_that_ends_later() {
    let limit = |reported, until| ReportedLimit {
        limit: ServiceLimit::RateLimited,
        until: UnixTime::from_seconds(until),
        reported: UnixTime::from_seconds(reported),
        api: None,
    };
    let older = Merged::of("a", Some(limit(1, 100)), None, None);
    let newer = Merged::of("b", Some(limit(2, 50)), None, None);
    let standing = older.join(newer);
    let standing = standing.standing(UnixTime::from_seconds(10)).unwrap();
    assert_eq!(
        (standing.machine.as_str(), standing.value.until.seconds()),
        ("b", 50)
    );
}
