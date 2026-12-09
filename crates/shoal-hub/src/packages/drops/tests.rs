use serde_json::json;
use shoal_protocol::hub::{
    MemberKind,
    availability::{AvailabilityReason, Classified},
};

use super::*;
use crate::packages::tests::hub;

fn machine(name: &str, availability: Availability, last_seen: UnixTime) -> Member {
    Member {
        id: MemberId::from(name.to_owned()),
        number: Default::default(),
        kind: MemberKind::Machine,
        name: name.into(),
        version: None,
        joined_at: UnixTime::from_seconds(0),
        last_seen: Some(last_seen),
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

fn listed(machine: &str, id: &str, number: u32, fields: serde_json::Value) -> Listed {
    let mut space = json!({
        "machine": machine,
        "id": id,
        "number": number,
        "name": id,
        "status": "inactive",
        "reported_at": 0,
    });
    space
        .as_object_mut()
        .unwrap()
        .extend(fields.as_object().unwrap().clone());
    serde_json::from_value(space).unwrap()
}

/// The fields of a listed space whose running agent reports `turn`.
fn turn(turn: &str) -> serde_json::Value {
    json!({"space_state": {
        "presence": {"state": "ready"}, "agent": {"state": "running", "turn": turn},
        "work": {"blocked": false}, "retention": [],
    }})
}

#[test]
fn an_intermittent_or_sleeping_machine_away_for_half_an_hour_has_dropped() {
    let now = UnixTime::now();
    let long_ago = now - UNREACHABLE_FOR;
    let lately = now - Duration::from_secs(60);
    let directory = Directory {
        machines: vec![
            machine("laptop", Availability::Intermittent, long_ago),
            machine("tablet", Availability::Intermittent, lately),
            machine("desk", Availability::AlwaysOn, long_ago),
            machine("studio", Availability::AlwaysOn, long_ago),
        ],
        ..Directory::default()
    };
    let asleep = HashSet::from([MemberId::from("studio".to_owned())]);
    let dropped: Vec<&str> = (dropped(&directory, now, &asleep).into_iter())
        .map(|(machine, _)| machine.name.as_str())
        .collect();
    assert_eq!(dropped, ["laptop", "studio"]);
}

#[test]
fn a_machine_drops_only_half_an_hour_after_its_planned_restart_s_window() {
    let now = UnixTime::now();
    let long_ago = now - UNREACHABLE_FOR - UNREACHABLE_FOR;
    let restarting = |name: &str, until| Member {
        restarting_until: Some(until),
        ..machine(name, Availability::Intermittent, long_ago)
    };
    let directory = Directory {
        machines: vec![
            restarting("laptop", now - UNREACHABLE_FOR),
            restarting("tablet", now - Duration::from_secs(60)),
        ],
        ..Directory::default()
    };
    let dropped: Vec<(&str, UnixTime)> = (dropped(&directory, now, &HashSet::new()).into_iter())
        .map(|(machine, seen)| (machine.name.as_str(), seen))
        .collect();
    assert_eq!(dropped, [("laptop", long_ago)]);
}

#[test]
fn a_space_had_something_to_do_with_a_working_agent_a_queued_one_or_a_held_event() {
    let directory = Directory {
        spaces: vec![
            listed("laptop", "working", 1, turn("working")),
            listed("laptop", "queued", 2, json!({"status": "queued"})),
            listed("laptop", "told", 3, json!({})),
            listed("laptop", "idle", 4, json!({})),
            listed("desk", "elsewhere", 5, turn("working")),
        ],
        ..Directory::default()
    };
    let held = HashSet::from([SpaceId::from("told".to_owned())]);
    let laptop = MemberId::from("laptop".to_owned());
    let busy: Vec<&str> = (busy_spaces(&directory, &laptop, &held).into_iter())
        .map(|listed| listed.space.id.as_str())
        .collect();
    assert_eq!(busy, ["working", "queued", "told"]);
}

#[test]
fn the_alert_says_how_far_behind_each_package_is_and_what_takes_it_over() {
    let dropped_at = UnixTime::now();
    let behind = dropped_at - Duration::from_secs(20 * 60);
    let spaces = [
        listed("laptop", "plan", 7, json!({"unsent_since": behind})),
        listed("laptop", "fix", 8, json!({})),
        listed("laptop", "spike", 9, json!({})),
    ];
    let busy: Vec<&Listed> = spaces.iter().collect();
    let kept = HashMap::from([
        (SpaceId::from("plan".to_owned()), dropped_at),
        (SpaceId::from("fix".to_owned()), dropped_at),
    ]);
    let laptop = machine("laptop", Availability::Intermittent, dropped_at);
    let away = (dropped_at, UNREACHABLE_FOR, false);
    let message = drop_message(&laptop, away, (&busy, &kept), 2);
    // Each space with a package names how far behind it is and its
    // restore; one without names none.
    assert!(
        message.contains("20m 0s") && message.contains("shoal restore s7"),
        "{message}"
    );
    assert!(message.contains("shoal restore s8"), "{message}");
    assert!(!message.contains("shoal restore s9"), "{message}");
    assert!(message.contains(" 2 other"), "{message}");
}

#[tokio::test]
async fn each_drop_alerts_once() {
    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root, "", &["laptop"]).await;
    let laptop = MemberId::from("laptop".to_owned());
    let (first, second) = (UnixTime::from_seconds(100), UnixTime::from_seconds(200));
    let taken = [
        hub.take_drop(&laptop, first).await.unwrap(),
        hub.take_drop(&laptop, first).await.unwrap(),
        hub.take_drop(&laptop, second).await.unwrap(),
    ];
    assert_eq!(taken, [true, false, true]);
}

#[tokio::test]
async fn a_space_busy_before_a_shutdown_counts_as_having_something_to_do() {
    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root, "", &["laptop"]).await;
    let laptop = MemberId::from("laptop".to_owned());
    let talk = SpaceId::from("talk".to_owned());
    let notice = (Vec::new(), vec![talk.clone()]);
    hub.hear_going_dark(&laptop, notice).await.unwrap();
    let since = UnixTime::from_seconds(0);
    let held = held(&hub.store.state(), &laptop, since).unwrap();
    assert_eq!(held.spaces, HashSet::from([talk]));
}
