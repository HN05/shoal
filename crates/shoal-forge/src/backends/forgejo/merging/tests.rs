use serde_json::{Value, json};

use crate::{
    items::merging::MergeRequests,
    test_support::{Reply, Server, agent_on, json_reply, repo_on, routed},
};
use shoal_forge_types::{backends::ForgeKind, numbers::PullNumber};
use shoal_refs::CommitId;

const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

async fn mark_merged(reply: Reply) -> (Server, anyhow::Result<()>) {
    mark_merged_reading(reply, json!({"number": 7, "state": "open"})).await
}

/// `pull` is the PR as Forgejo serves it after the merge request.
async fn mark_merged_reading(reply: Reply, pull: Value) -> (Server, anyhow::Result<()>) {
    let server = routed(vec![
        ("POST", "/repos/team/app/pulls/7/merge", reply),
        ("GET", "/repos/team/app/pulls/7", json_reply(pull)),
    ]);
    let repo = repo_on(&server, ForgeKind::Forgejo, "team/app");
    let account = agent_on(&server, "token");
    let commit = CommitId::from(COMMIT);
    let marked = repo
        .mark_merged(&account, PullNumber::new(7), &commit)
        .await;
    (server, marked)
}

fn reply(status: u16, body: &str) -> Reply {
    (status, Vec::new(), body.into())
}

#[tokio::test]
async fn marking_merged_sends_the_manual_merge_with_the_commit() {
    let (server, marked) = mark_merged(reply(200, "")).await;
    marked.unwrap();
    let received = server.received();
    let body: Value = serde_json::from_str(&received[0].body).unwrap();
    assert_eq!(
        body,
        json!({"Do": "manually-merged", "MergeCommitID": COMMIT})
    );
}

#[tokio::test]
async fn a_repository_without_manual_merges_names_the_setting() {
    let message =
        r#"{"message": "manually-merged is not an allowed merge style for this repository"}"#;
    let (_, marked) = mark_merged(reply(405, message)).await;
    let error = format!("{:#}", marked.unwrap_err());
    assert!(error.contains("allow_manual_merge"), "{error}");
}

#[tokio::test]
async fn a_commit_outside_the_base_branch_is_named() {
    let (_, marked) = mark_merged(reply(409, "{}")).await;
    let error = format!("{:#}", marked.unwrap_err());
    let named = format!(
        "could not mark pr7 merged at {COMMIT}: the PR's base branch does not hold the commit"
    );
    assert!(error.contains(&named), "{error}");
}

#[tokio::test]
async fn another_refusal_keeps_the_forges_message() {
    let message = r#"{"message": "User not allowed to merge PR"}"#;
    let (_, marked) = mark_merged(reply(405, message)).await;
    let error = format!("{:#}", marked.unwrap_err());
    assert!(error.contains("User not allowed to merge PR"), "{error}");
    assert!(!error.contains("allow_manual_merge"), "{error}");
}

fn merged_at(commit: &str) -> Value {
    json!({"number": 7, "title": "Queue", "state": "closed", "merged": true,
        "merge_commit_sha": commit, "user": {"login": "dev"}, "labels": [],
        "head": {"ref": "topic", "sha": COMMIT}, "base": {"ref": "main"}})
}

#[tokio::test]
async fn a_retry_of_a_pr_merged_at_the_commit_succeeds() {
    let already_merged = reply(405, r#"{"message": ""}"#);
    let (_, marked) = mark_merged_reading(already_merged, merged_at(COMMIT)).await;
    marked.unwrap();
}

#[tokio::test]
async fn a_pr_merged_at_another_commit_keeps_the_refusal() {
    let already_merged = reply(405, r#"{"message": ""}"#);
    let other = "fedcba9876543210fedcba9876543210fedcba98";
    let (_, marked) = mark_merged_reading(already_merged, merged_at(other)).await;
    let error = format!("{:#}", marked.unwrap_err());
    assert!(error.contains("HTTP 405"), "{error}");
}

#[tokio::test]
async fn merge_rules_read_the_repository_settings() {
    let server = routed(vec![(
        "GET",
        "/repos/team/app",
        json_reply(
            json!({"default_merge_style": "merge", "default_delete_branch_after_merge": false}),
        ),
    )]);
    let repo = repo_on(&server, ForgeKind::Forgejo, "team/app");
    let account = agent_on(&server, "token");

    let rules = repo.merge_rules(&account).await.unwrap();

    assert!(!rules.deletes_branch);
}
