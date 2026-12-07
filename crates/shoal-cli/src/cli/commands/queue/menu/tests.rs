use super::*;

/// A launch waiting on this machine in the space `ui`.
fn launch() -> Waiting {
    Waiting::Entry(Box::new(
        serde_json::from_value(serde_json::json!({
            "machine": null,
            "here": true,
            "entry": {
                "id": "entry",
                "kind": "launch",
                "repository_id": "repo",
                "name": "ui",
                "agent": "claude",
                "issue_title": null,
                "state": "queued",
                "position": 1,
                "created_at": 0,
                "space_id": "ui",
            },
        }))
        .unwrap(),
    ))
}

fn offered(waiting: &Waiting, may_start: bool) -> Vec<Action> {
    let actions = actions(waiting, may_start).into_iter();
    actions.map(|(action, _)| action).collect()
}

#[test]
fn an_entry_starts_only_where_the_limits_permission_lets() {
    assert_eq!(
        offered(&launch(), true),
        [Action::Start, Action::StartAttached, Action::Cancel]
    );
    assert_eq!(offered(&launch(), false), [Action::Cancel]);
}

#[test]
fn a_pooled_start_starts_without_attaching_where_the_limits_permission_lets() {
    let pooled = Waiting::Pooled(
        serde_json::from_value(serde_json::json!({"id": "docs", "number": 5, "name": "docs"}))
            .unwrap(),
    );
    assert_eq!(offered(&pooled, true), [Action::Start, Action::Cancel]);
    assert_eq!(offered(&pooled, false), [Action::Cancel]);
}
