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

/// A space's port `web` on `number`, and its request for the secret `deploy`.
fn leases(number: u16) -> Leases {
    serde_json::from_value(serde_json::json!({
        "ports": [{"workspace_id": "w1", "name": "web", "port": number, "env_var": "WEB_PORT", "reason": null}],
        "requests": [{"kind": "secrets", "name": "deploy", "request": "s12/ap1", "status": "pending", "reason": "release"}],
    }))
    .unwrap()
}

#[test]
fn a_section_of_leases_tells_of_each_lease() {
    let content = Content::Leases(Box::new(leases(3001)));
    let expected = facts(&[("ports/web", "held"), ("secrets/deploy", "pending")]);
    assert_eq!(Facts::of_content(&content), expected);
}

#[test]
fn a_path_to_a_lease_s_value_tells_of_that_value() {
    let told = |number| Facts::of_lease_value(&leases(number), LeaseField::Number);
    assert_eq!(told(3001), facts(&[("number", "3001")]));
    assert_ne!(told(3001), told(3002));
    let none = Facts::of_lease_value(&Leases::default(), LeaseField::Number);
    assert_eq!(none, Facts::default());
}

/// The history of the clean requests `ids`, newest first, all `status`.
fn history(ids: impl Iterator<Item = i64>, status: &str) -> Facts {
    let requests: Vec<serde_json::Value> = ids
        .map(|id| {
            serde_json::json!({
                "id": id, "workspace_id": "w1", "workspace_name": "fix", "repository_id": "r1",
                "execution_id": null, "requested_at": 1, "updated_at": 2, "attempts": 1,
                "request": {
                    "request_id": id.to_string(), "clean": true, "name": "default",
                    "profile": null, "device": null, "runtime": null, "reason": "Verify prompts",
                },
                "status": status, "action": null, "simulator_id": null, "udid": null,
                "apps_removed": null, "erase_completed": false, "evicted": [], "error": null,
            })
        })
        .collect();
    let content = serde_json::from_value(serde_json::json!(requests));
    Facts::of_content(&Content::History {
        requests: content.unwrap(),
    })
}

#[test]
fn a_full_page_of_history_tells_of_each_new_request() {
    let before = history((1..=20).rev(), "acquired");
    assert_eq!(before, facts(&[("newest request", "#20 acquired")]));
    let after = history((2..=21).rev(), "acquired");
    assert_eq!(before.changes(&after).len(), 1);
    let failed = history((1..=20).rev(), "failed");
    assert_eq!(before.changes(&failed).len(), 1);
    assert_eq!(history(std::iter::empty(), "acquired"), Facts::default());
}
