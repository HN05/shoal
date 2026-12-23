use serde_json::{Value, json};

use crate::{
    conventions::labels::history::LabelHistoryRequests,
    test_support::{agent_on, json_reply, repo_on, routed},
};
use shoal_forge_types::{
    backends::ForgeKind, conventions::labels::history::LabelAddition, numbers::PullNumber,
};
use shoal_refs::CommitId;
use shoal_time::UnixTime;

fn label(name: &str, body: &str, login: &str, at: &str) -> Value {
    json!({"type": "label", "body": body, "label": {"name": name},
        "user": {"login": login}, "created_at": at})
}

/// The first page lost 47 of its 50 events to review code comments, which
/// the PR's reviews count.
#[tokio::test]
async fn a_short_timeline_page_does_not_end_the_label_read() {
    let server = routed(vec![
        (
            "GET",
            "/repos/team/app/pulls/7/reviews",
            json_reply(json!([{"id": 1, "comments_count": 40}, {"id": 2, "comments_count": 7}])),
        ),
        (
            "GET",
            "/repos/team/app/issues/7/timeline?limit=50&page=1",
            json_reply(json!([
                label("queue", "1", "kim", "2026-12-20T10:00:00+01:00"),
                {"type": "comment", "body": "1", "user": {"login": "kim"}, "created_at": "2026-12-20T10:01:00+01:00"},
                label("ready", "1", "bot", "2026-12-21T10:00:00Z"),
            ])),
        ),
        (
            "GET",
            "/repos/team/app/issues/7/timeline?limit=50&page=2",
            json_reply(json!([
                label("queue", "", "kim", "2026-12-21T11:00:00Z"),
                label("queue", "1", "claude-dev", "2026-12-21T12:00:00Z"),
                label("ready", "", "bot", "2026-12-21T13:00:00Z"),
                {"type": "label", "body": "1", "label": null, "user": {"login": "bot"}, "created_at": "garbled"},
            ])),
        ),
        (
            "GET",
            "/repos/team/app/issues/7/timeline?limit=50&page=3",
            json_reply(Value::Null),
        ),
    ]);
    let repo = repo_on(&server, ForgeKind::Forgejo, "team/app");
    let account = agent_on(&server, "token");
    let addition = |name| repo.label_addition(&account, PullNumber::new(7), name);
    assert_eq!(
        addition("queue").await.unwrap(),
        Some(LabelAddition {
            login: "claude-dev".into(),
            at: UnixTime::from_rfc3339("2026-12-21T12:00:00Z").unwrap(),
        })
    );
    assert_eq!(addition("ready").await.unwrap(), None);
}

fn push(force: bool, commits: &[&str]) -> Value {
    let body = json!({"is_force_push": force, "commit_ids": commits}).to_string();
    json!({"type": "pull_push", "body": body, "user": {"login": "kim"},
        "created_at": "2026-12-20T09:00:00Z"})
}

/// The head that the timeline `events` say the queue label went on at,
/// while the PR's head is now `c1`.
async fn labelled_head(events: Value) -> Option<CommitId> {
    let server = routed(vec![
        (
            "GET",
            "/repos/team/app/pulls/7/reviews",
            json_reply(json!([])),
        ),
        (
            "GET",
            "/repos/team/app/issues/7/timeline?limit=50&page=1",
            json_reply(events),
        ),
        (
            "GET",
            "/repos/team/app/issues/7/timeline?limit=50&page=2",
            json_reply(Value::Null),
        ),
    ]);
    let repo = repo_on(&server, ForgeKind::Forgejo, "team/app");
    let account = agent_on(&server, "token");
    let current = CommitId::from("c1");
    let head = repo.labelled_head(&account, PullNumber::new(7), "queue", &current);
    head.await.unwrap()
}

#[tokio::test]
async fn a_label_covers_the_head_of_the_push_before_it() {
    let events = json!([
        push(false, &["a1", "a2"]),
        push(true, &["a2", "b1"]),
        label("queue", "1", "kim", "2026-12-20T10:00:00Z"),
        push(false, &["c1"]),
    ]);
    assert_eq!(labelled_head(events).await, Some(CommitId::from("b1")));
}

#[tokio::test]
async fn a_push_naming_no_commit_leaves_the_label_after_it_on_no_known_head() {
    let garbled = json!({"type": "pull_push", "body": "{", "user": {"login": "kim"},
        "created_at": "2026-12-20T09:00:00Z"});
    for unnamed in [garbled, push(false, &[])] {
        let events = json!([
            push(false, &["c1"]),
            unnamed,
            label("queue", "1", "kim", "2026-12-20T10:00:00Z"),
        ]);
        assert_eq!(labelled_head(events).await, None);
    }
}
