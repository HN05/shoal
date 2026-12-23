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

fn label(name: &str, added: bool) -> PullEvent {
    PullEvent::Label(event(name, added, "kim", 10))
}

fn push(head: &str) -> PullEvent {
    PullEvent::Push {
        head: Some(CommitId::from(head)),
    }
}

#[test]
fn a_label_covers_the_head_the_last_push_before_it_left() {
    let events = [push("a"), push("b"), label("queue", true), push("c")];
    let current = CommitId::from("c");
    let head = labelled_head(&events, "queue", false, &current);
    assert_eq!(head, Some(CommitId::from("b")));
}

#[test]
fn a_label_on_a_pr_never_pushed_covers_its_head() {
    let events = [label("ready", true), label("queue", true)];
    let current = CommitId::from("c");
    let head = labelled_head(&events, "queue", false, &current);
    assert_eq!(head, Some(current));
}

#[test]
fn a_label_with_only_later_pushes_or_since_removed_covers_no_known_head() {
    let current = CommitId::from("c");
    let unknown = [label("queue", true), push("c")];
    assert_eq!(labelled_head(&unknown, "queue", false, &current), None);
    let removed = [push("a"), label("queue", true), label("queue", false)];
    assert_eq!(labelled_head(&removed, "queue", false, &current), None);
}

#[test]
fn a_push_of_an_unnamed_head_leaves_the_label_after_it_covering_no_known_head() {
    let unnamed = PullEvent::Push { head: None };
    let current = CommitId::from("c");
    let after = [push("a"), unnamed.clone(), label("queue", true)];
    assert_eq!(labelled_head(&after, "queue", false, &current), None);
    let before = [unnamed, push("b"), label("queue", true)];
    let head = labelled_head(&before, "queue", false, &current);
    assert_eq!(head, Some(CommitId::from("b")));
}
