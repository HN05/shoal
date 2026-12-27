use super::*;

fn facts(pairs: &[(&str, &str)]) -> Facts {
    let pairs: Vec<(String, String)> = (pairs.iter())
        .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
        .collect();
    Facts::from_pairs(&pairs)
}

#[test]
fn facts_that_come_go_and_change_differ() {
    let before = facts(&[("a", "1"), ("b", "2"), ("c", "3")]);
    let now = facts(&[("b", "2"), ("c", "4"), ("d", "5")]);
    let changes: Vec<(String, Option<String>, Option<String>)> = (before.changes(&now).into_iter())
        .map(|change| (change.fact, change.from, change.to))
        .collect();
    let some = |text: &str| Some(text.to_owned());
    assert_eq!(
        changes,
        [
            ("a".into(), some("1"), None),
            ("c".into(), some("3"), some("4")),
            ("d".into(), None, some("5")),
        ]
    );
    assert_eq!(now.changes(&now), []);
}

#[test]
fn an_agent_that_starts_and_stops_its_turns_changes_nothing() {
    let turning = [
        ListStatus::Working,
        ListStatus::Waiting,
        ListStatus::Asleep,
        ListStatus::Stopped,
        ListStatus::Queued,
        ListStatus::Inactive,
    ];
    for status in turning {
        assert_eq!(settled(status), "in progress", "{status:?}");
    }
    for status in [
        ListStatus::NeedsInput,
        ListStatus::Failed,
        ListStatus::Ready,
    ] {
        assert_ne!(settled(status), "in progress", "{status:?}");
    }
}

#[test]
fn a_log_tells_of_the_states_it_records() {
    let state = |from: ListStatus, to: ListStatus| FactChange {
        fact: "state".into(),
        from: Some(settled(from).into()),
        to: Some(settled(to).into()),
    };
    assert!(logged(&state(ListStatus::Working, ListStatus::Ready)));
    assert!(!logged(&state(ListStatus::Working, ListStatus::NeedsInput)));
}

#[test]
fn a_space_that_watches_shows_no_state_that_one_of_its_turns_left() {
    let shown = |status: ListStatus| {
        let facts = facts(&[("name", "work"), ("state", settled(status))]);
        facts.without_turns()
    };
    let turning = shown(ListStatus::Working);
    for status in [
        ListStatus::NeedsInput,
        ListStatus::Ready,
        ListStatus::Failed,
    ] {
        assert_eq!(shown(status), turning, "{status:?}");
    }
    for status in [ListStatus::Blocked, ListStatus::Finished] {
        assert_ne!(shown(status), turning, "{status:?}");
    }
}
