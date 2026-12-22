use super::*;

fn event(label: &str, added: bool, login: &str, at: i64) -> LabelEvent {
    LabelEvent {
        label: label.into(),
        added,
        login: login.into(),
        at: UnixTime::from_seconds(at),
    }
}

#[test]
fn the_latest_addition_names_its_adder_and_time() {
    let events = [
        event("queue", true, "kim", 10),
        event("queue", false, "kim", 20),
        event("queue", true, "dev", 30),
        event("ready", true, "bot", 40),
    ];
    assert_eq!(
        latest_addition(&events, "queue", false),
        Some(LabelAddition {
            login: "dev".into(),
            at: UnixTime::from_seconds(30),
        })
    );
}

#[test]
fn a_label_removed_after_its_addition_has_no_addition() {
    let events = [
        event("queue", true, "kim", 10),
        event("queue", false, "dev", 20),
    ];
    assert_eq!(latest_addition(&events, "queue", false), None);
    assert_eq!(latest_addition(&events, "ready", false), None);
}

#[test]
fn names_match_as_the_forge_matches_them() {
    let events = [event("Queue", true, "kim", 10)];
    assert_eq!(latest_addition(&events, "queue", false), None);
    assert!(latest_addition(&events, "queue", true).is_some());
}
