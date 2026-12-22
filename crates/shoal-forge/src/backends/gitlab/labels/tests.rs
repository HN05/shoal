use serde_json::json;

use crate::{
    conventions::labels::history::LabelHistoryRequests,
    test_support::{agent_on, json_reply, repo_on, routed},
};
use shoal_forge_types::{backends::ForgeKind, numbers::PullNumber};

#[tokio::test]
async fn the_resource_label_events_name_who_added_a_label_it_still_carries() {
    let event = |action: &str, name: &str, user: &str, at: &str| json!({"action": action, "label": {"name": name}, "user": {"username": user}, "created_at": at});
    let server = routed(vec![(
        "GET",
        "/merge_requests/7/resource_label_events",
        json_reply(json!([
            event("add", "queue", "kim", "2026-12-20T10:00:00.120Z"),
            event("remove", "queue", "kim", "2026-12-20T11:00:00.120Z"),
            event("add", "queue", "dev", "2026-12-21T09:00:00.120Z"),
            {"action": "add", "label": null, "user": {"username": "bot"}, "created_at": "2026-12-21T09:30:00.120Z"},
            event("add", "ready", "bot", "2026-12-21T10:00:00.120Z"),
            event("remove", "ready", "bot", "2026-12-21T11:00:00.120Z"),
        ])),
    )]);
    let repo = repo_on(&server, ForgeKind::GitLab, "team/app");
    let account = agent_on(&server, "token");
    let addition = |name| repo.label_addition(&account, PullNumber::new(7), name);
    let queue = addition("queue").await.unwrap().unwrap();
    assert_eq!(queue.login, "dev");
    assert_eq!(addition("ready").await.unwrap(), None);
}
