use super::*;
use shoal_protocol::executions::{AccountFingerprint, UpstreamAccount};
use shoal_protocol::hub::upstream_limits::{KeyReport, SharedKey};
use shoal_protocol::time::UnixTime;

fn probed(at: i64) -> LimitsReport {
    let key = SharedKey {
        account: UpstreamAccount {
            upstream: "https://gateway".into(),
            account: AccountFingerprint::of_digest("a1".into()),
        },
        model: Some("glm-5.3".into()),
    };
    LimitsReport {
        keys: vec![KeyReport {
            key,
            limit: None,
            lift: None,
            probed: Some(UnixTime::from_seconds(at)),
        }],
    }
}

fn reported(relay: &Relay, machine: &str, report: LimitsReport) {
    relay.report_while(MemberId::from(machine), machine.into(), report, || true);
}

/// The machines whose reports `news` carries, with their reports.
fn carried(news: &LimitNews) -> Vec<(String, LimitsReport)> {
    let machines = match news {
        LimitNews::Whole(machines) => machines.clone(),
        LimitNews::Machine(machine) => vec![machine.clone()],
        LimitNews::Dropped { .. } => Vec::new(),
    };
    (machines.into_iter())
        .map(|machine| (machine.name, machine.report))
        .collect()
}

#[test]
fn a_follower_takes_every_other_machines_report_at_once() {
    let relay = Relay::default();
    reported(&relay, "a", probed(1));
    reported(&relay, "b", probed(2));
    let following = relay.follow(&MemberId::from("a"));
    assert_eq!(carried(&following.first), [("b".to_owned(), probed(2))]);
}

#[test]
fn a_follower_takes_the_others_changes_but_not_its_own() {
    let relay = Relay::default();
    let a = MemberId::from("a");
    let mut news = relay.follow(&a).news;
    reported(&relay, "a", probed(1));
    reported(&relay, "b", probed(2));
    let first = news.try_recv().unwrap();
    assert_eq!(Relay::taken(&a, first), None);
    let second = Relay::taken(&a, news.try_recv().unwrap()).unwrap();
    assert_eq!(carried(&second), [("b".to_owned(), probed(2))]);
}

#[test]
fn a_late_report_of_a_closed_link_changes_nothing() {
    let relay = Relay::default();
    reported(&relay, "b", probed(2));
    let b = MemberId::from("b");
    relay.report_while(b.clone(), "b".into(), probed(1), || false);
    let following = relay.follow(&MemberId::from("a"));
    assert_eq!(carried(&following.first), [("b".to_owned(), probed(2))]);
}

#[test]
fn a_link_that_opened_meanwhile_keeps_its_machines_report() {
    let relay = Relay::default();
    reported(&relay, "b", probed(2));
    relay.forget_while(&MemberId::from("b"), || false);
    let following = relay.follow(&MemberId::from("a"));
    assert_eq!(carried(&following.first), [("b".to_owned(), probed(2))]);
    relay.forget_while(&MemberId::from("b"), || true);
    assert_eq!(carried(&relay.follow(&MemberId::from("a")).first), []);
}

#[test]
fn a_revoked_machines_report_goes() {
    let relay = Relay::default();
    reported(&relay, "b", probed(2));
    let mut news = relay.follow(&MemberId::from("a")).news;
    relay.forget(&MemberId::from("b"));
    let dropped = news.try_recv().unwrap();
    assert_eq!(
        dropped,
        LimitNews::Dropped {
            machine: MemberId::from("b")
        }
    );
    let following = relay.follow(&MemberId::from("a"));
    assert_eq!(carried(&following.first), []);
}
