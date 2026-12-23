use serde_json::json;

use super::*;

const HUB: &str = "the hub is offline";

fn space(id: &str, name: &str, line: &str) -> EntityView {
    serde_json::from_value(json!({
        "selector": id,
        "entity": {"kind": "space", "id": id, "name": name},
        "error": line,
    }))
    .unwrap()
}

fn listing(views: Vec<EntityView>, partial: &[&str]) -> Views {
    Views {
        partial: partial.iter().map(ToString::to_string).collect(),
        ..views.into()
    }
}

/// The changes `views` make, each as its kind and what it is of.
fn advance(members: &mut Members, views: Views) -> Vec<String> {
    texts(&members.advance(views).unwrap())
}

fn texts(changes: &[LiveChange]) -> Vec<String> {
    let text = changes.iter().map(|change| match change {
        LiveChange::Snapshot(_) => "snapshot".to_owned(),
        LiveChange::Added { index, view } => format!("added {} at {index}", view.selector.unwrap()),
        LiveChange::Changed { view } => format!("changed {}", view.selector.unwrap()),
        LiveChange::Moved {
            selector, index, ..
        } => format!("moved {} to {index}", selector.unwrap()),
        LiveChange::Removed { selector, .. } => format!("removed {}", selector.unwrap()),
        LiveChange::Partial { partial } => format!("partial {partial:?}"),
    });
    text.collect()
}

#[test]
fn entities_that_join_change_and_leave_are_told_apart() {
    let first = listing(vec![space("s1", "api", "a"), space("s2", "web", "b")], &[]);
    let mut members = Members::of(&first).unwrap();

    let next = || listing(vec![space("s2", "site", "b"), space("s3", "ios", "c")], &[]);
    let changes = advance(&mut members, next());
    assert_eq!(changes, ["removed s1", "changed s2", "added s3 at 1"]);
    assert!(advance(&mut members, next()).is_empty());
}

/// A listing of the spaces `ids` names, in its order.
fn spaces(ids: &str, partial: &[&str]) -> Views {
    let views = ids.split_whitespace().map(|id| space(id, id, "ready"));
    listing(views.collect(), partial)
}

/// The changes from `before` to `after`, and the order they leave.
fn reordered(before: &str, after: Views) -> (Vec<String>, String) {
    let mut views = spaces(before, &[]);
    let changes = Members::of(&views).unwrap().advance(after).unwrap();
    let told = texts(&changes);
    for change in changes {
        views.apply(change);
    }
    let order = views.views.iter().map(|view| view.selector.unwrap());
    let order = order.map(|selector| selector.to_string());
    (told, order.collect::<Vec<_>>().join(" "))
}

#[test]
fn the_changes_leave_the_order_of_the_last_read() {
    for (before, after, told) in [
        ("s1", "s2 s1", vec!["added s2 at 0"]),
        ("s1 s2 s3", "s3 s1 s2", vec!["moved s3 to 0"]),
        ("s1 s2 s3", "s2 s3", vec!["removed s1"]),
        (
            "s1 s2 s3",
            "s4 s3 s2",
            vec!["removed s1", "added s4 at 0", "moved s3 to 1"],
        ),
    ] {
        let (changes, order) = reordered(before, spaces(after, &[]));
        assert_eq!((changes, order.as_str()), (to_owned(&told), after));
    }
}

#[test]
fn an_entity_whose_source_fails_stays_behind_the_one_it_followed() {
    let partial = format!("partial [{HUB:?}]");
    for (after, told, order) in [
        ("s1 s3", vec![], "s1 s2 s3"),
        ("s4 s1 s3", vec!["added s4 at 0"], "s4 s1 s2 s3"),
        ("s2 s3", vec![], "s1 s2 s3"),
    ] {
        let told = [&[partial.as_str()], told.as_slice()].concat();
        let left = reordered("s1 s2 s3", spaces(after, &[HUB]));
        assert_eq!(left, (to_owned(&told), order.to_owned()));
    }
}

fn to_owned(texts: &[&str]) -> Vec<String> {
    texts.iter().map(ToString::to_string).collect()
}

#[test]
fn a_source_that_stops_answering_removes_nothing_until_it_answers() {
    let mut members = Members::of(&listing(vec![space("s1", "api", "a")], &[])).unwrap();
    let partial = format!("partial [{HUB:?}]");
    assert_eq!(
        advance(&mut members, listing(Vec::new(), &[HUB])),
        [partial]
    );
    assert!(advance(&mut members, listing(Vec::new(), &[HUB])).is_empty());
    let changes = advance(&mut members, listing(Vec::new(), &[]));
    assert_eq!(changes, ["partial []", "removed s1"]);
}

#[test]
fn an_entity_listed_while_a_source_fails_is_not_that_sources() {
    let first = listing(vec![space("s1", "api", "a")], &[HUB]);
    let mut members = Members::of(&first).unwrap();
    let changes = advance(&mut members, listing(Vec::new(), &[HUB]));
    assert_eq!(changes, ["removed s1"]);
}

#[test]
fn a_failed_read_keeps_the_members_and_says_why_once() {
    let listed = || listing(vec![space("s1", "api", "a")], &[]);
    let mut members = Members::of(&listed()).unwrap();
    let failed = |members: &mut Members| members.unread("502 from the forge".to_owned());
    let changes = failed(&mut members);
    assert!(matches!(
        changes.as_slice(),
        [LiveChange::Partial { partial }] if partial == &["502 from the forge"]
    ));
    assert!(failed(&mut members).is_empty());
    assert_eq!(advance(&mut members, listed()), ["partial []"]);
}
