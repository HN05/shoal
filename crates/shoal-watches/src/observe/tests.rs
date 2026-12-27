use std::collections::{BTreeMap, BTreeSet};

use proptest::prelude::*;
use shoal_forge_types::updates::SnapshotState;
use shoal_protocol::list_status::ListStatus;

use super::*;
use crate::stand_in::space;

fn at(seconds: i64) -> UnixTime {
    UnixTime::from_seconds(seconds)
}

fn every() -> WatchedChanges {
    WatchedChanges::default()
}

fn pr() -> Identity {
    Identity::Item {
        url: "https://forge.example.com/a/b/pulls/1".parse().unwrap(),
    }
}

fn found(identity: Identity, facts: &[(&str, &str)], activity: Activity) -> Found {
    let facts: Vec<(String, String)> = (facts.iter())
        .map(|(fact, value)| ((*fact).to_owned(), (*value).to_owned()))
        .collect();
    Found {
        identity,
        selector: "s3".parse().unwrap(),
        name: None,
        facts: Some(Facts::from_pairs(&facts)),
        activity,
    }
}

fn reading(found: Vec<Found>) -> Reading {
    Reading {
        found,
        ..Reading::default()
    }
}

fn events(last: i64, texts: &[&str], kept: Kept) -> Activity {
    Activity::Events(Events {
        source: "here".into(),
        last,
        texts: texts.iter().map(ToString::to_string).collect(),
        kept,
        late: false,
    })
}

/// A history read after the facts.
fn late(events: Activity) -> Activity {
    match events {
        Activity::Events(events) => Activity::Events(Events {
            late: true,
            ..events
        }),
        other => other,
    }
}

fn state(state: SnapshotState) -> Activity {
    Activity::Item(Box::new(Snapshot::default().with_state(Some(state))))
}

/// What the watch saw of `first`, and what `then` changes.
fn between(first: Found, then: Found, follows: Follows) -> Vec<What> {
    let held = observe(
        &every(),
        None,
        reading(vec![first]),
        Follows::Closely,
        at(1),
    );
    assert_eq!(held.changes, []);
    let now = observe(
        &every(),
        Some(held.members),
        reading(vec![then]),
        follows,
        at(2),
    );
    now.changes.into_iter().map(|heard| heard.what).collect()
}

fn gap(changes: &[What]) -> bool {
    changes.iter().any(|what| matches!(what, What::Gap { .. }))
}

#[test]
fn a_fact_that_the_log_of_a_space_tells_is_told_once() {
    let first = found(
        space("three"),
        &[("state", "ready")],
        events(1, &[], Kept::Whole),
    );
    let then = |texts: &[&str]| {
        let facts = [("state", "in progress"), ("machine", "m2")];
        found(space("three"), &facts, events(2, texts, Kept::Whole))
    };
    let changes = between(first, then(&["ready mark withdrawn"]), Follows::Closely);
    assert!(
        matches!(&changes[..], [What::Event { .. }, What::Fact(fact)] if fact.fact == "machine"),
        "{changes:?}"
    );
}

#[test]
fn an_item_that_merged_and_left_its_set_says_so_before_it_goes() {
    let first = found(pr(), &[], state(SnapshotState::Open));
    let held = observe(
        &every(),
        None,
        reading(vec![first]),
        Follows::Closely,
        at(1),
    )
    .members;
    let gone = Reading {
        missing: vec![Missing {
            identity: pr(),
            access: Access::Reads,
            activity: state(SnapshotState::Merged),
        }],
        ..Reading::default()
    };
    let now = observe(&every(), Some(held), gone, Follows::Closely, at(2));
    let changes: Vec<&What> = now.changes.iter().map(|heard| &heard.what).collect();
    assert!(
        matches!(&changes[..], [What::Event { text }, What::Removed] if text.contains("merged")),
        "{changes:?}"
    );
    assert!(now.members.is_empty());
}

#[test]
fn an_item_read_after_a_suspension_leaves_a_gap_as_its_forge_keeps_no_history() {
    let open = || found(pr(), &[("state", "open")], state(SnapshotState::Open));
    assert_eq!(between(open(), open(), Follows::Closely), []);
    let changes = between(open(), open(), Follows::Suspension);
    assert_eq!(
        changes,
        [What::Gap {
            now: "state open".into()
        }]
    );
}

#[test]
fn a_history_tells_of_a_gap_only_where_it_may_lack_something() {
    let first = || found(space("three"), &[], events(1, &[], Kept::Whole));
    let then = |kept| found(space("three"), &[], events(2, &[], kept));
    for (kept, follows, expected) in [
        (Kept::Whole, Follows::Closely, false),
        (Kept::Whole, Follows::Suspension, false),
        // Shoal deletes old events all the time.
        (Kept::Unsure, Follows::Closely, false),
        (Kept::Unsure, Follows::Suspension, true),
        (Kept::Cut, Follows::Closely, true),
        (Kept::Cut, Follows::Suspension, true),
    ] {
        let changes = between(first(), then(kept), follows);
        assert_eq!(gap(&changes), expected, "{kept:?} {follows:?}");
    }
}

#[test]
fn a_page_of_a_history_has_everything_since_an_entry_it_reaches() {
    for (last, oldest, full, kept) in [
        (5, Some(4), true, Kept::Whole),
        (5, Some(5), true, Kept::Whole),
        (5, Some(6), true, Kept::Cut),
        (0, Some(6), true, Kept::Cut),
        // Entries of other spaces may have the numbers between.
        (5, Some(6), false, Kept::Unsure),
        (5, None, false, Kept::Unsure),
        (0, Some(6), false, Kept::Whole),
        (0, None, false, Kept::Whole),
    ] {
        assert_eq!(
            Kept::since(last, oldest, full),
            kept,
            "{last} {oldest:?} {full}"
        );
    }
}

#[test]
fn an_entity_unread_since_a_suspension_leaves_its_gap_once_it_is_read() {
    let first = found(space("three"), &[], Activity::None);
    let held = observe(
        &every(),
        None,
        reading(vec![first]),
        Follows::Closely,
        at(1),
    )
    .members;
    let unread = found(space("three"), &[], Activity::Unread);
    let still = observe(
        &every(),
        Some(held),
        reading(vec![unread]),
        Follows::Suspension,
        at(2),
    );
    assert_eq!(still.changes, []);
    let read = found(space("three"), &[], Activity::None);
    let caught = observe(
        &every(),
        Some(still.members),
        reading(vec![read]),
        Follows::Closely,
        at(3),
    );
    assert!(matches!(
        caught.changes[..],
        [Heard {
            what: What::Gap { .. },
            ..
        }]
    ));
}

#[test]
fn facts_that_could_not_be_read_change_nothing() {
    let first = found(space("three"), &[("machine", "m1")], Activity::None);
    let then = Found {
        facts: None,
        ..found(space("three"), &[], Activity::None)
    };
    assert_eq!(between(first, then, Follows::Closely), []);
}

#[test]
fn facts_first_read_after_the_first_look_change_nothing() {
    let unread = Found {
        facts: None,
        ..found(space("three"), &[], Activity::None)
    };
    let read = || found(space("three"), &[("machine", "m1")], Activity::None);
    assert_eq!(between(unread, read(), Follows::Closely), []);
}

#[test]
fn a_history_that_starts_late_leaves_the_facts_to_tell_what_changed() {
    let cases = [
        (pr(), state(SnapshotState::Merged), "merged"),
        (space("three"), events(4, &[], Kept::Whole), "done"),
    ];
    for (identity, activity, now) in cases {
        let first = found(identity.clone(), &[("state", "open")], Activity::Unread);
        for activity in [activity, Activity::Unread] {
            let then = found(identity.clone(), &[("state", now)], activity);
            let changes = between(first.clone(), then, Follows::Closely);
            assert!(
                matches!(&changes[..], [What::Fact(fact)] if fact.to.as_deref() == Some(now)),
                "{identity}: {changes:?}"
            );
        }
    }
}

#[test]
fn a_change_between_the_first_facts_and_the_first_position_is_told_once() {
    let log = |texts: &[&str]| late(events(4, texts, Kept::Whole));
    let closed = || state(SnapshotState::Closed);
    let cases: [(Identity, [&str; 2], [Activity; 3]); 2] = [
        (
            pr(),
            ["open", "closed"],
            [closed(), closed(), state(SnapshotState::Open)],
        ),
        (
            space("three"),
            ["in progress", ListStatus::Finished.label()],
            [log(&[]), log(&[]), log(&["completion undone"])],
        ),
    ];
    for (identity, [before, now], [first, second, third]) in cases {
        let look = |held: Option<Vec<Member>>, state: &str, activity: Activity| {
            let read = reading(vec![found(identity.clone(), &[("state", state)], activity)]);
            observe(&every(), held, read, Follows::Closely, at(1))
        };
        let start = look(None, before, first);
        assert_eq!(start.changes, []);
        for unread in [None, Some(Activity::Unread)] {
            let mut members = start.members.clone();
            let mut told = Vec::new();
            for activity in unread.into_iter().chain([second.clone()]) {
                let seen = look(Some(members), now, activity);
                told.extend(seen.changes);
                members = seen.members;
            }
            assert!(
                matches!(&told[..], [Heard { what: What::Fact(fact), .. }] if fact.to.as_deref() == Some(now)),
                "{identity}: {told:?}"
            );
            // From then on, the history alone tells.
            let after = look(Some(members), before, third.clone());
            assert!(
                matches!(
                    &after.changes[..],
                    [Heard {
                        what: What::Event { .. },
                        ..
                    }]
                ),
                "{identity}: {:?}",
                after.changes
            );
        }
    }
}

/// What one read finds: the spaces its set lists, each with the value of a
/// fact, and those whose access nothing decides.
#[derive(Debug, Clone)]
struct Look {
    listed: BTreeMap<u8, u8>,
    unknown: BTreeSet<u8>,
}

fn look() -> impl Strategy<Value = Look> {
    let listed = proptest::collection::btree_map(0..4_u8, 0..3_u8, 0..4);
    let unknown = proptest::collection::btree_set(0..4_u8, 0..3);
    (listed, unknown).prop_map(|(listed, unknown)| Look { listed, unknown })
}

fn numbered(number: u8) -> Identity {
    space(&number.to_string())
}

impl Look {
    fn reading(&self, held: &[Member]) -> Reading {
        let listed = |identity: &Identity| self.listed.keys().any(|it| numbered(*it) == *identity);
        Reading {
            found: (self.listed.iter())
                .map(|(number, value)| {
                    let value = value.to_string();
                    found(numbered(*number), &[("fact", &value)], Activity::None)
                })
                .collect(),
            missing: (held.iter())
                .filter(|held| !listed(&held.identity))
                .map(|held| Missing {
                    identity: held.identity.clone(),
                    access: match self.unknown.iter().any(|it| numbered(*it) == held.identity) {
                        true => Access::Unknown,
                        false => Access::Reads,
                    },
                    activity: Activity::None,
                })
                .collect(),
            partial: Vec::new(),
        }
    }
}

fn applied(facts: &mut BTreeMap<String, String>, change: &Heard) {
    let key = change.identity.to_string();
    match &change.what {
        What::Added { state } => {
            assert!(facts.insert(key, state.clone()).is_none(), "it was there");
        }
        What::Removed => {
            assert!(facts.remove(&key).is_some(), "it was not there");
        }
        What::Fact(change) => {
            let shown = |value: &Option<String>| format!("fact {}", value.as_deref().unwrap());
            let before = facts.insert(key, shown(&change.to));
            assert_eq!(before, Some(shown(&change.from)));
        }
        other => panic!("nothing tells {other:?}"),
    }
}

fn shown(members: &[Member]) -> BTreeMap<String, String> {
    (members.iter())
        .map(|member| {
            (
                member.identity.to_string(),
                member.facts.as_ref().unwrap().summary(),
            )
        })
        .collect()
}

proptest! {
    /// Whoever saw the first read knows from the changes alone what every
    /// later one saw.
    #[test]
    fn the_changes_told_lead_from_each_read_to_the_next(
        first in look(),
        then in proptest::collection::vec(look(), 0..8),
        suspended in any::<bool>(),
    ) {
        let follows = match suspended {
            true => Follows::Suspension,
            false => Follows::Closely,
        };
        let first = observe(&every(), None, first.reading(&[]), Follows::Closely, at(1));
        let mut members = first.members;
        let mut known = shown(&members);
        for look in then {
            let reading = look.reading(&members);
            let now = observe(&every(), Some(members.clone()), reading, follows, at(2));
            for change in &now.changes {
                if !matches!(change.what, What::Gap { .. }) {
                    applied(&mut known, change);
                }
            }
            members = now.members;
            prop_assert_eq!(&known, &shown(&members));
        }
    }

    /// `on` leaves changes out and alters nothing else.
    #[test]
    fn a_watch_on_some_changes_sees_the_same(first in look(), then in look()) {
        let first = observe(&every(), None, first.reading(&[]), Follows::Closely, at(1));
        let read = |on: &WatchedChanges| {
            let held = Some(first.members.clone());
            observe(on, held, then.reading(&first.members), Follows::Closely, at(2))
        };
        let all = read(&every());
        for (on, kept) in [
            (r#"["added"]"#, WatchedChange::Added),
            (r#"["removed"]"#, WatchedChange::Removed),
            (r#"["changed"]"#, WatchedChange::Changed),
        ] {
            let some = read(&serde_json::from_str(on).unwrap());
            prop_assert_eq!(shown(&some.members), shown(&all.members));
            let expected: Vec<Heard> = (all.changes.iter())
                .filter(|change| kept == match change.what {
                    What::Added { .. } => WatchedChange::Added,
                    What::Removed => WatchedChange::Removed,
                    _ => WatchedChange::Changed,
                })
                .cloned()
                .collect();
            prop_assert_eq!(some.changes, expected);
        }
    }

    /// However many reads a history takes, each of its events is told once,
    /// in order.
    #[test]
    fn a_history_is_told_once_however_often_it_is_read(
        counts in proptest::collection::vec(0..4_usize, 1..8),
    ) {
        let mut held: Option<Vec<Member>> = None;
        let mut told = Vec::new();
        let mut last = 0;
        for count in counts {
            let new: Vec<String> = (0..count).map(|index| (last + index).to_string()).collect();
            last += count;
            // A first read has no position to tell events from.
            let texts: Vec<&str> = match held.is_some() {
                true => new.iter().map(String::as_str).collect(),
                false => Vec::new(),
            };
            let activity = events(i64::try_from(last).unwrap(), &texts, Kept::Whole);
            let read = reading(vec![found(space("three"), &[], activity)]);
            let first = held.is_none();
            let now = observe(&every(), held, read, Follows::Closely, at(1));
            told.extend(now.changes.into_iter().map(|heard| heard.what));
            if first {
                prop_assert!(told.is_empty());
            }
            let position = now.members[0].position.clone();
            let read = match position {
                Some(Position::Event { last, .. }) => usize::try_from(last).ok(),
                _ => None,
            };
            prop_assert_eq!(read, Some(last));
            held = Some(now.members);
        }
        let numbers: Vec<usize> = (told.iter())
            .map(|what| match what {
                What::Event { text } => text.parse().unwrap(),
                other => panic!("nothing tells {other:?}"),
            })
            .collect();
        let first = numbers.first().copied().unwrap_or(last);
        prop_assert_eq!(numbers, (first..last).collect::<Vec<_>>());
    }
}
