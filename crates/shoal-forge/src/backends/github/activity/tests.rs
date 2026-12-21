use super::*;
use crate::items::item::ItemSteps;
use serde_json::json;
use shoal_forge_types::items::item::Current;
use shoal_forge_types::updates::UpdateKind;
use shoal_forge_types::updates::{SnapshotKind, SnapshotState};
use shoal_time::UnixTime;

fn pull(mergeable: Value) -> Current {
    let pull = json!({"number": 7, "title": "Fix", "state": "open", "body": "",
        "head": {"ref": "topic", "sha": "abc"}, "base": {"ref": "main", "sha": "base"},
        "mergeable": mergeable});
    ForgeRepo::parse("git@github.com:team/project.git")
        .unwrap()
        .current(ItemKind::Pr, 7, &pull)
        .unwrap()
}

fn runs(runs: Value) -> Value {
    json!({"total_count": runs.as_array().unwrap().len(), "check_runs": runs})
}

fn statuses(statuses: Value) -> Value {
    json!({"total_count": statuses.as_array().unwrap().len(), "statuses": statuses})
}

fn snapshot(mergeable: Value, runs: &Value, statuses: &Value) -> Snapshot {
    let mut checks = check_runs("abc", runs).unwrap();
    checks.extend(commit_statuses("abc", statuses).unwrap());
    let mut snapshot = Snapshot::of(SnapshotKind::Pr, Some(SnapshotState::Open));
    snapshot.record_keyed_checks(&pull(mergeable), Ok(checks));
    snapshot
}

#[test]
fn checks_keep_the_keys_states_and_revisions_gh_reported() {
    let runs = runs(json!([
        {"name": "rust", "status": "completed", "conclusion": "failure",
         "details_url": "https://github.com/team/project/actions/runs/1/job/2",
         "started_at": "2026-10-01T10:00:00Z", "completed_at": "2026-10-01T10:05:00Z"},
        {"name": "review", "status": "in_progress", "conclusion": null,
         "details_url": "review/1", "started_at": "2026-10-01T10:00:00Z", "completed_at": null},
    ]));
    let statuses = statuses(json!([
        {"context": "deploy", "state": "success", "target_url": null,
         "created_at": "2026-10-01T11:00:00Z"},
    ]));
    let checks = snapshot(json!(true), &runs, &statuses).checks;
    let check = |name: &str, state, revision: &str| Check {
        name: name.into(),
        state,
        revision: revision.into(),
        description: None,
    };
    let expected = [
        (
            ":deploy",
            check(
                "deploy",
                CheckState::Success,
                r#""abc":null:"2026-10-01T11:00:00Z""#,
            ),
        ),
        (
            "https://github.com/team/project/actions/runs/1/job/2:rust",
            check(
                "rust",
                CheckState::Failure,
                r#""abc":"2026-10-01T10:05:00Z":"2026-10-01T10:00:00Z""#,
            ),
        ),
        (
            "review/1:review",
            check(
                "review",
                CheckState::InProgress,
                r#""abc":null:"2026-10-01T10:00:00Z""#,
            ),
        ),
    ];
    assert_eq!(
        checks.into_iter().collect::<Vec<_>>(),
        expected.map(|(key, check)| (key.to_owned(), check))
    );
}

#[test]
fn github_checks_carry_a_status_description_or_a_runs_output_title() {
    let runs = runs(json!([
        {"name": "rust", "status": "completed", "conclusion": "failure",
         "details_url": "rust/1", "output": {"title": "2 tests failed"},
         "started_at": "2026-10-01T10:00:00Z", "completed_at": "2026-10-01T10:05:00Z"},
    ]));
    let statuses = statuses(json!([
        {"context": "shoal/review", "state": "failure", "target_url": null,
         "description": "1/1 commit reviewed, 1 finding open: s3/t9",
         "created_at": "2026-10-01T11:00:00Z"},
        {"context": "deploy", "state": "success", "target_url": null, "description": "",
         "created_at": "2026-10-01T11:00:00Z"},
    ]));
    let checks = snapshot(json!(true), &runs, &statuses).checks;
    let described: Vec<_> = (checks.values())
        .map(|check| (check.name.as_str(), check.description.as_deref()))
        .collect();
    assert_eq!(
        described,
        [
            ("deploy", None),
            (
                "shoal/review",
                Some("1/1 commit reviewed, 1 finding open: s3/t9")
            ),
            ("rust", Some("2 tests failed")),
        ]
    );
}

#[test]
fn github_checks_read_as_the_heads_they_ran_on() {
    let statuses = statuses(json!([
        {"context": "shoal/review", "state": "pending", "target_url": null,
         "created_at": "2026-10-01T11:00:00Z"},
    ]));
    let snapshot = snapshot(json!(true), &runs(json!([])), &statuses);
    let checks: Vec<_> = (snapshot.head_checks())
        .map(|check| (check.name, check.result))
        .collect();
    assert_eq!(checks, [("shoal/review".to_owned(), CheckState::Pending)]);
}

#[test]
fn github_status_reruns_on_the_same_head_wake_again() {
    let mut status = json!([{"context": "deploy", "state": "success",
        "target_url": "deploy", "created_at": "first"}]);
    let before = snapshot(json!(true), &runs(json!([])), &statuses(status.clone()));
    status[0]["created_at"] = json!("rerun");
    let next = snapshot(json!(true), &runs(json!([])), &statuses(status));
    let updates = before.changes(&next, "pr");
    assert_eq!(updates.len(), 1);
    assert_eq!(updates[0].kind, UpdateKind::CiCompleted);
}

#[test]
fn completed_checks_wake_individually_while_other_checks_run() {
    let mut checks = json!([
        {"name": "rust", "status": "in_progress", "conclusion": null, "details_url": "rust/1"},
        {"name": "review", "status": "completed", "conclusion": "success", "details_url": "review/1"},
    ]);
    let pending = statuses(json!([{"context": "deploy", "state": "pending"}]));
    let mut observed = snapshot(json!(false), &runs(checks.clone()), &pending);
    let mut first = Snapshot::of(SnapshotKind::Pr, Some(SnapshotState::Open));
    first.conflict = observed.conflict;
    first.conflict_at = observed.conflict_at.clone();
    observed.normalize(&first, UnixTime::from_seconds(1000));
    let updates = first.changes(&observed, "pr");
    assert_eq!(
        updates.iter().map(|u| u.kind).collect::<Vec<_>>(),
        [UpdateKind::CiCompleted, UpdateKind::MergeConflict]
    );
    assert_eq!(updates[0].message, "review: success");
    assert!(observed.changes(&observed, "pr").is_empty());

    checks[0]["status"] = json!("completed");
    checks[0]["conclusion"] = json!("failure");
    let next = snapshot(json!(false), &runs(checks), &pending);
    let updates = observed.changes(&next, "pr");
    assert_eq!(updates.len(), 1);
    assert_eq!(updates[0].message, "rust: failure");
    assert!(check_runs("abc", &json!({"total_count": 2, "check_runs": []})).is_err());
}

#[test]
fn drafts_report_their_conflicts() {
    let mut value = json!({"number": 7, "title": "Fix", "state": "open", "draft": true,
        "head": {"ref": "topic", "sha": "abc"}, "base": {"ref": "main"}, "mergeable": false});
    let repo = ForgeRepo::parse("git@github.com:team/project.git").unwrap();
    assert_eq!(
        repo.current(ItemKind::Pr, 7, &value).unwrap().conflict,
        Some(true)
    );
    value["mergeable"] = Value::Null;
    assert_eq!(
        repo.current(ItemKind::Pr, 7, &value).unwrap().conflict,
        None
    );
}

#[test]
fn comments_are_keyed_by_id_and_ignore_reactions() {
    let mut comment = json!({"id": 1, "node_id": "IC_1", "body": "hello",
        "user": {"login": "a"}, "reactions": {}, "updated_at": "first"});
    let (key, entry) = comment_entries(std::slice::from_ref(&comment))
        .unwrap()
        .remove(0);
    assert_eq!(key, "1");
    assert_eq!(entry.author, "a");
    // The migration from node IDs writes stored comments in this shape.
    assert_eq!(entry.fingerprint, json!({"body": "hello"}).to_string());
    comment["reactions"] = json!({"+1": 1});
    comment["updated_at"] = json!("reacted");
    let reacted = comment_entries(std::slice::from_ref(&comment)).unwrap();
    assert_eq!(reacted[0].1, entry);
    comment["body"] = json!("edited");
    let edited = comment_entries(std::slice::from_ref(&comment)).unwrap();
    assert_ne!(edited[0].1, entry);
}

#[test]
fn reviews_are_keyed_by_id_and_change_with_their_state() {
    let review = json!({"id": 2, "node_id": "PRR_2", "body": "", "state": "COMMENTED"});
    let (key, entry) = review_entries(std::slice::from_ref(&review))
        .unwrap()
        .remove(0);
    assert_eq!(key, "2");
    let saved = json!({"body": "", "state": "COMMENTED"});
    assert_eq!(entry.fingerprint, saved.to_string());
    let approved = json!({"id": 2, "body": "", "state": "APPROVED"});
    assert_ne!(review_entries(&[approved]).unwrap()[0].1, entry);
}

#[tokio::test]
async fn merged_prs_report_head_checks_and_inline_comments_without_conflicts() -> Result<()> {
    use crate::test_support::{Server, agent_on, repo_on};
    use shoal_forge_types::backends::ForgeKind;

    let server = Server::start(|request| {
        let body = match request.line.split('?').next().unwrap() {
            "GET /api/v3/repos/team/repo/pulls/7" => json!({
                "number": 7, "title": "Fix", "state": "closed", "merged": true,
                "head": {"ref": "topic", "sha": "abc"}, "base": {"ref": "main"},
                "merge_commit_sha": "merged", "mergeable": false
            }),
            "GET /api/v3/repos/team/repo/commits/abc/check-runs" => {
                runs(json!([{"name": "rust", "status": "completed", "conclusion": "success"}]))
            }
            "GET /api/v3/repos/team/repo/commits/abc/status" => statuses(json!([])),
            "GET /api/v3/repos/team/repo/pulls/7/comments" => json!([{"id": 4, "body": "Why?"}]),
            "GET /api/v3/repos/team/repo/issues/7/comments"
            | "GET /api/v3/repos/team/repo/pulls/7/reviews" => json!([]),
            _ => return (404, Vec::new(), Vec::new()),
        };
        (200, Vec::new(), body.to_string().into())
    });
    let repo = repo_on(&server, ForgeKind::GitHub, "team/repo");
    let read = pr_activity(&repo, &agent_on(&server, "agent"), PullNumber::new(7)).await?;
    assert_eq!(read.state(), Some(SnapshotState::Merged));
    assert_eq!(read.head_conflict(), Some(false));
    let previous = Snapshot::of(SnapshotKind::Pr, Some(SnapshotState::Merged));
    let updates = previous.changes(&read, "pr");
    assert_eq!(updates.len(), 2, "{updates:?}");
    assert!(
        updates[0].message.contains("new inline comment"),
        "{updates:?}"
    );
    assert_eq!(updates[1].kind, UpdateKind::CiCompleted);
    assert_eq!(updates[1].check.as_ref().unwrap().name, "rust");
    Ok(())
}

#[test]
fn line_comments_name_their_thread_and_reviews_are_reviews() {
    let comments = [
        json!({"id": 10, "body": "Why?", "user": {"login": "ann"}}),
        json!({"id": 11, "in_reply_to_id": 10, "body": "Because", "user": {"login": "bob"}}),
    ];
    let parts: Vec<_> = (line_entries(&comments).unwrap().into_iter())
        .map(|(key, entry)| (key, entry.part))
        .collect();
    assert_eq!(
        parts,
        [
            ("10".into(), Some(ReviewPart::line(10, 10))),
            ("11".into(), Some(ReviewPart::line(11, 10)))
        ]
    );
    let review = json!({"id": 2, "body": "", "state": "APPROVED"});
    let reviews = review_entries(&[review]).unwrap();
    assert_eq!(reviews[0].1.part, Some(ReviewPart::Review));
}
