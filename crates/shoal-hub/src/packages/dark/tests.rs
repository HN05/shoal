use std::time::Duration;

use serde_json::json;
use shoal_protocol::{
    hub::{
        Member, MemberKind,
        availability::{AvailabilityReason, Classified},
        directory::{Listed, Report},
    },
    placement::snapshot::Capacity,
};

use super::*;
use crate::packages::tests::{hub, report, send_built};

fn id(id: &str) -> SpaceId {
    SpaceId::from(id.to_owned())
}

/// Each space the hub records `member`'s packages lagging for, with
/// since when, and when it recorded `member` dark.
async fn recorded(hub: &Hub, member: &str) -> (Option<UnixTime>, Vec<(String, Option<UnixTime>)>) {
    let member = MemberId::from(member.to_owned());
    let state = hub.store.state();
    let (dark, lags) = (dark_at(&state, &member), lags_of(&state, &member));
    let mut lags: Vec<(String, Option<UnixTime>)> = (lags.into_iter())
        .map(|(space, since)| (space.to_string(), since))
        .collect();
    lags.sort();
    (dark, lags)
}

#[tokio::test]
async fn a_package_sent_after_the_notice_catches_its_space_up_until_the_link_opens() {
    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root, "", &["laptop"]).await;
    report(&hub, "laptop", &["plan", "fix"]).await;
    let laptop = MemberId::from("laptop".to_owned());
    let behind = UnixTime::from_seconds(100);
    let lagging = vec![
        Lagging {
            space: id("fix"),
            since: Some(behind),
        },
        Lagging {
            space: id("plan"),
            since: None,
        },
    ];
    hub.hear_going_dark(&laptop, (lagging, vec![id("plan")]))
        .await
        .unwrap();
    let dark_machines = taking_over::dark_machines(&hub.store.state());
    assert_eq!(dark_machines[0].busy, [id("plan")].into());
    let (dark, lags) = recorded(&hub, "laptop").await;
    assert!(dark.is_some());
    assert_eq!(
        lags,
        [("fix".to_owned(), Some(behind)), ("plan".to_owned(), None)]
    );
    // Its machine's clock runs behind the hub's.
    let built_at = dark.unwrap() - Duration::from_secs(5);
    let sent = send_built(&hub, ("laptop", "plan"), b"package", built_at);
    sent.await.unwrap();
    let (_, lags) = recorded(&hub, "laptop").await;
    assert_eq!(lags, [("fix".to_owned(), Some(behind))]);
    hub.hear_back(&laptop).await;
    assert_eq!(recorded(&hub, "laptop").await, (None, Vec::new()));
    let busy = hub.store.state().all::<BusyKind>().count();
    assert_eq!(busy, 0);
}

#[tokio::test]
async fn only_a_drop_while_the_last_report_said_at_risk_goes_dark() {
    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root, "", &["laptop", "desk"]).await;
    let daemon = crate::stand_in::StandIn::default();
    let changes = Report::Changes {
        changed: Vec::new(),
        removed: Vec::new(),
    };
    for (member, at_risk) in [("laptop", true), ("desk", false)] {
        let capacity = Capacity {
            at_risk,
            ..Capacity::default()
        };
        let member = MemberId::from(member.to_owned());
        (hub.capacities).keep((&member, Some(1)), &changes, Some(capacity), None);
        hub.hear_link_end(&daemon, &member, &End::Closed).await;
    }
    assert!(recorded(&hub, "laptop").await.0.is_some());
    assert!(recorded(&hub, "desk").await.0.is_none());
}

#[tokio::test]
async fn a_link_the_hub_stopped_leaves_a_member_at_risk_not_dark() {
    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root, "", &["laptop"]).await;
    let daemon = crate::stand_in::StandIn::default();
    let changes = Report::Changes {
        changed: Vec::new(),
        removed: Vec::new(),
    };
    let capacity = Capacity {
        at_risk: true,
        ..Capacity::default()
    };
    let laptop = MemberId::from("laptop".to_owned());
    (hub.capacities).keep((&laptop, Some(1)), &changes, Some(capacity), None);
    hub.hear_link_end(&daemon, &laptop, &End::Stopped).await;
    assert!(recorded(&hub, "laptop").await.0.is_none());
}

#[test]
fn only_a_link_that_dropped_while_the_hub_runs_counts_a_member_at_risk_dark() {
    let ended = |by_hub, at_risk| Ended {
        at: UnixTime::from_seconds(5),
        by_hub,
        at_risk,
    };
    assert_eq!(link_end(ended(false, true), None), LinkEnd::GoesDark);
    assert_eq!(link_end(ended(true, true), None), LinkEnd::Silence);
    assert_eq!(link_end(ended(false, false), None), LinkEnd::Silence);
}

#[test]
fn a_drop_after_a_restart_s_notice_starts_its_window_whatever_the_risk() {
    let (since, at) = (UnixTime::from_seconds(4), UnixTime::from_seconds(5));
    let ended = |by_hub, at_risk| Ended {
        at,
        by_hub,
        at_risk,
    };
    let announced = Some(PlannedRestart::Announced { since });
    let away = |at_risk| {
        LinkEnd::Restarting(PlannedRestart::Away {
            since,
            dropped_at: at,
            at_risk,
        })
    };
    assert_eq!(link_end(ended(false, true), announced), away(true));
    assert_eq!(link_end(ended(false, false), announced), away(false));
    assert_eq!(link_end(ended(true, true), announced), LinkEnd::Silence);
}

fn machine(name: &str, availability: Availability) -> Member {
    Member {
        id: MemberId::from(name.to_owned()),
        number: Default::default(),
        kind: MemberKind::Machine,
        name: name.into(),
        version: None,
        joined_at: UnixTime::from_seconds(0),
        last_seen: None,
        connected: false,
        restarting_until: None,
        hub: false,
        availability: Some(Classified {
            availability,
            reason: AvailabilityReason::Set,
        }),
        capacity: None,
        speeds: Default::default(),
        exclusive: None,
        unreported: None,
    }
}

fn listed(machine: &str, id: &str, unsent_since: Option<UnixTime>) -> Listed {
    serde_json::from_value(json!({
        "machine": machine,
        "id": id,
        "number": 1,
        "name": id,
        "status": "inactive",
        "reported_at": 0,
        "unsent_since": unsent_since,
    }))
    .unwrap()
}

#[test]
fn a_drop_at_risk_lags_as_the_last_report_said_and_unknown_where_no_package_is_kept_current() {
    let behind = UnixTime::now() - Duration::from_secs(60);
    let directory = Directory {
        machines: vec![
            machine("laptop", Availability::Intermittent),
            machine("desk", Availability::AlwaysOn),
        ],
        spaces: vec![
            listed("laptop", "fix", Some(behind)),
            listed("laptop", "plan", None),
            listed("desk", "build", None),
        ],
        ..Directory::default()
    };
    let laptop = MemberId::from("laptop".to_owned());
    let lagging = Lagging {
        space: id("fix"),
        since: Some(behind),
    };
    assert_eq!(reported_lags(&directory, &laptop), [lagging]);
    let desk = MemberId::from("desk".to_owned());
    let unknown = Lagging {
        space: id("build"),
        since: None,
    };
    assert_eq!(reported_lags(&directory, &desk), [unknown]);
}

#[test]
fn only_a_member_with_a_dark_time_is_dark() {
    let row = |id: &str, dark_at: Option<i64>| crate::members::record::HubMember {
        id: MemberId::from(id.to_owned()),
        number: None,
        kind: shoal_protocol::hub::MemberKind::Machine,
        key: "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"
            .parse()
            .unwrap(),
        battery: None,
        availability: Default::default(),
        stored: crate::members::record::StoredMember {
            dark_at: dark_at.map(UnixTime::from_seconds),
            takeover_after_minutes: Some(30),
            ..crate::members::record::StoredMember::new(id, UnixTime::from_seconds(0))
        },
    };
    let dark = dark(&[row("laptop", Some(5)), row("desk", None)]);
    let laptop = Dark {
        member: MemberId::from("laptop".to_owned()),
        dark_at: UnixTime::from_seconds(5),
        takeover_after_minutes: Some(30),
    };
    assert_eq!(dark, [laptop]);
}

#[test]
fn a_package_catches_its_space_up_once_it_arrived_since_its_machine_went_dark() {
    let dark_at = Some(UnixTime::from_seconds(5));
    assert!(catches_up(dark_at, UnixTime::from_seconds(5)));
    assert!(!catches_up(dark_at, UnixTime::from_seconds(4)));
    assert!(!catches_up(None, UnixTime::from_seconds(9)));
}

pub(super) fn lags() -> Vec<StoredLag> {
    let lag = |space: &str, since| StoredLag {
        space_id: id(space),
        member_id: MemberId::from("laptop".to_owned()),
        since,
    };
    vec![
        lag("behind", Some(UnixTime::from_seconds(1_700_000_000))),
        lag("unknown", None),
    ]
}

pub(super) fn dark_spaces() -> Vec<DarkSpace> {
    vec![DarkSpace {
        space_id: id("busy"),
        member_id: MemberId::from("laptop".to_owned()),
    }]
}
