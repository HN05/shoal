use serde_json::json;

use crate::{
    conventions::labels::history::LabelHistoryRequests,
    test_support::{agent_on, json_reply, repo_on, routed},
};
use shoal_forge_types::{backends::ForgeKind, numbers::PullNumber};

#[tokio::test]
async fn the_issue_events_name_who_added_a_label_it_still_carries() {
    let event = |kind: &str, name: &str, login: &str, at: &str| json!({"event": kind, "label": {"name": name}, "actor": {"login": login}, "created_at": at});
    let server = routed(vec![(
        "GET",
        "/repos/team/app/issues/7/events",
        json_reply(json!([
            event("labeled", "queue", "kim", "2026-12-20T10:00:00Z"),
            event("unlabeled", "queue", "kim", "2026-12-20T11:00:00Z"),
            event("labeled", "queue", "dev", "2026-12-21T09:00:00Z"),
            {"event": "assigned", "actor": {"login": "kim"}, "created_at": "2026-12-21T09:30:00Z"},
            event("labeled", "ready", "bot", "2026-12-21T10:00:00Z"),
            event("unlabeled", "ready", "bot", "2026-12-21T11:00:00Z"),
        ])),
    )]);
    let repo = repo_on(&server, ForgeKind::GitHub, "team/app");
    let account = agent_on(&server, "token");
    let addition = |name| repo.label_addition(&account, PullNumber::new(7), name);
    let queue = addition("queue").await.unwrap().unwrap();
    assert_eq!(queue.login, "dev");
    assert_eq!(addition("ready").await.unwrap(), None);
}
