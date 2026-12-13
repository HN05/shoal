use super::*;
use crate::test_support::{Server, agent_on, repo_on};
use serde_json::json;

const UPDATED: &str = "2026-12-10T20:10:00Z";

#[tokio::test]
async fn changed_items_include_later_pages_and_edited_pr_comments() -> Result<()> {
    let server = Server::start(|request| {
        let line = &request.line;
        let row = |n| json!({"number":n,"updated_at":UPDATED});
        let body = if line.contains("issues?state=all&since=") {
            if line.ends_with("&page=1") {
                Value::Array((1..=50).map(row).collect())
            } else {
                json!([row(51)])
            }
        } else if line.contains("issues/comments?since=") {
            json!([{"id":1,"issue_url":"","pull_request_url":"https://forge/team/repo/pulls/77","updated_at":UPDATED}])
        } else if line.contains("pulls?state=open") {
            json!([])
        } else {
            return (400, vec![], vec![]);
        };
        (200, vec![], body.to_string().into())
    });
    let repo = repo_on(&server, ForgeKind::Forgejo, "team/repo");
    let open = (
        ItemNumber::Pr(PullNumber::new(1)),
        Some(SnapshotState::Open),
    );
    let changes = repo
        .changes_since(
            &agent_on(&server, "reader"),
            UnixTime::EPOCH,
            None,
            [open].into_iter(),
        )
        .await?;
    for n in [1, 51, 77] {
        let pull = ItemNumber::Pr(PullNumber::new(n));
        assert!(changes.changed(pull, None), "{n}");
        assert!(!changes.changed(pull, Some(&changes)), "{n}");
    }
    assert!(!changes.changed(ItemNumber::Issue(IssueNumber::new(52)), None));
    Ok(())
}

#[test]
fn an_issue_change_leaves_a_separately_numbered_pr_alone() -> Result<()> {
    let repo = ForgeRepo::parse("https://gitlab.com/team/repo")?;
    let mut changes = Changes::default();
    let [issue, pull] = shared_numbers(7);
    let row = json!({"iid":7, "updated_at": UPDATED});
    changes.record(&repo, Source::Issues, &row)?;
    assert!(changes.changed(issue, None));
    assert!(!changes.changed(pull, None));
    assert!(
        changes
            .record(&repo, Source::Pulls, &json!({"iid":7}))
            .is_err()
    );
    Ok(())
}

#[test]
fn a_base_push_changes_mergeability_and_a_head_push_requires_a_full_read() -> Result<()> {
    let repo = ForgeRepo::parse("https://forge.example/team/repo")?;
    let mut changes = Changes::default();
    let pull = ItemNumber::Pr(PullNumber::new(5));
    let mut seen = Snapshot::default().with_state(Some(SnapshotState::Open));
    seen.details = Some(crate::updates::ItemDetails {
        title: "Fix".into(),
        draft: Some(false),
        base: Some("main".into()),
        ..Default::default()
    });
    seen.head = Some("topic1".into());
    seen.base = Some("base1".into());
    seen.conflict = Some(false);
    let listed = |head| {
        json!({"number":5,"title":"Fix","state":"open","mergeable":false,
        "head":{"ref":"topic","sha":head},"base":{"ref":"main","sha":"base2"}})
    };
    changes.record(&repo, Source::OpenPulls, &listed("topic1"))?;
    let next = changes.unchanged(pull, None, &seen).unwrap();
    assert_eq!(next.head_conflict(), Some(true));
    assert_eq!(next.base, Some("base2".into()));
    changes.record(&repo, Source::OpenPulls, &listed("topic2"))?;
    assert!(changes.unchanged(pull, None, &next).is_none());
    Ok(())
}

#[tokio::test]
async fn the_next_page_reveals_deleted_comments_on_an_issue_and_a_closed_pr() -> Result<()> {
    let server = Server::start(|request| {
        let line = &request.line;
        let body = if !line.contains("issues?state=all&sort=latest") {
            json!([])
        } else if line.ends_with("&page=1") {
            Value::Array(
                (3..=52)
                    .rev()
                    .map(|n| json!({"number":n,"comments":0}))
                    .collect(),
            )
        } else {
            json!([
                {"number":2,"title":"Fix","state":"closed","pull_request":{},"comments":0},
                {"number":1,"title":"Fix","state":"open","comments":0}
            ])
        };
        (200, vec![], body.to_string().into())
    });
    let repo = repo_on(&server, ForgeKind::Forgejo, "team/repo");
    let account = agent_on(&server, "reader");
    let issue = ItemNumber::Issue(IssueNumber::new(1));
    let mut snapshot = Snapshot::item(&repo.kind().current(
        &repo,
        ItemKind::Issue,
        1,
        &json!({"number":1,"title":"Fix","state":"open"}),
    )?);
    snapshot
        .comments
        .insert("discussion:7".into(), "old".into());
    let pull = ItemNumber::Pr(PullNumber::new(2));
    let closed = snapshot.clone().with_state(Some(SnapshotState::Closed));
    let items = || [(issue, None), (pull, closed.state())].into_iter();
    let first = repo
        .changes_since(&account, UnixTime::EPOCH, None, items())
        .await?;
    assert!(first.unchanged(issue, None, &snapshot).is_some());
    assert!(first.unchanged(pull, None, &closed).is_some());
    let second = repo
        .changes_since(&account, UnixTime::EPOCH, Some(&first), items())
        .await?;
    assert!(second.unchanged(issue, Some(&first), &snapshot).is_none());
    assert!(second.unchanged(pull, Some(&first), &closed).is_none());
    let pages = server
        .received()
        .into_iter()
        .filter(|request| request.line.contains("sort=latest"))
        .map(|request| request.line)
        .collect::<Vec<_>>();
    assert_eq!(pages.len(), 2, "{pages:?}");
    Ok(())
}

#[test]
fn two_label_edits_in_one_second_both_trigger_a_read() -> Result<()> {
    let repo = ForgeRepo::parse("https://forge.example/team/repo")?;
    let issue = ItemNumber::Issue(IssueNumber::new(7));
    let row = |name| json!({"number":7,"updated_at":UPDATED,"labels":[{"name":name}]});
    let mut first = Changes::default();
    let mut second = Changes::default();
    first.record(&repo, Source::Both, &row("review"))?;
    second.record(&repo, Source::Both, &row("ready"))?;
    assert!(second.changed(issue, Some(&first)));
    assert!(!second.changed(issue, Some(&second)));
    Ok(())
}

#[test]
fn a_retarget_at_the_same_commits_and_timestamp_requires_a_full_read() -> Result<()> {
    let repo = ForgeRepo::parse("https://forge.example/team/repo")?;
    let pull = ItemNumber::Pr(PullNumber::new(5));
    let mut row = json!({"number":5,"title":"Fix","state":"open","updated_at":UPDATED,
        "head":{"ref":"topic","sha":"abc"},"base":{"ref":"main","sha":"base"}});
    let mut seen = Snapshot::item(&repo.kind().current(&repo, ItemKind::Pr, 5, &row)?);
    seen.head = Some("abc".into());
    seen.base = Some("base".into());
    let mut before = Changes::default();
    before.record(&repo, Source::Both, &row)?;
    before.record(&repo, Source::OpenPulls, &row)?;
    assert!(before.unchanged(pull, Some(&before), &seen).is_some());
    let mut after = Changes::default();
    row["base"]["ref"] = json!("release");
    after.record(&repo, Source::Both, &row)?;
    after.record(&repo, Source::OpenPulls, &row)?;
    assert!(after.unchanged(pull, Some(&before), &seen).is_none());
    Ok(())
}

#[test]
fn an_open_pr_uses_the_forges_comment_count_even_when_it_excludes_reviews() -> Result<()> {
    let repo = ForgeRepo::parse("https://github.com/team/repo")?;
    let pull = ItemNumber::Pr(PullNumber::new(5));
    let mut row = json!({"number":5,"title":"Fix","state":"open","comments":1,
        "head":{"ref":"topic","sha":"abc"},"base":{"ref":"main","sha":"base"}});
    let current = repo.kind().current(&repo, ItemKind::Pr, 5, &row)?;
    let mut seen = Snapshot::pull(&repo, &current);
    seen.record_checks(&current, Ok(vec![]));
    seen.comments.insert("discussion:7".into(), "old".into());
    seen.comments.insert("reviews:8".into(), "review".into());
    let mut changes = Changes::default();
    changes.record(&repo, Source::OpenPulls, &row)?;
    assert!(changes.unchanged(pull, None, &seen).is_some());
    row["comments"] = json!(0);
    changes.record(&repo, Source::OpenPulls, &row)?;
    assert!(changes.unchanged(pull, None, &seen).is_none());
    Ok(())
}

#[tokio::test]
async fn an_issue_cannot_hide_a_missing_merge_request_with_the_same_number() -> Result<()> {
    let server = Server::start(|request| {
        let line = &request.line;
        let body = if line.contains("/issues?scope=all&state=all") {
            json!([{"iid":7,"title":"Fix","state":"opened","user_notes_count":0}])
        } else if line.contains("/merge_requests?scope=all&state=all") && line.ends_with("&page=1")
        {
            Value::Array((10..110).map(|n| json!({"iid":n})).collect())
        } else {
            json!([])
        };
        (200, vec![], body.to_string().into())
    });
    let repo = repo_on(&server, ForgeKind::GitLab, "team/repo");
    let account = agent_on(&server, "reader");
    let [issue, pull] = shared_numbers(7);
    let seen = Snapshot::item(&repo.kind().current(
        &repo,
        ItemKind::Issue,
        7,
        &json!({"iid":7,"title":"Fix","state":"opened"}),
    )?);
    let merged = Snapshot::default().with_state(Some(SnapshotState::Merged));
    let items = || [(issue, None), (pull, merged.state())].into_iter();
    let first = repo
        .changes_since(&account, UnixTime::EPOCH, None, items())
        .await?;
    assert!(first.unchanged(pull, None, &merged).is_some());
    let second = repo
        .changes_since(&account, UnixTime::EPOCH, Some(&first), items())
        .await?;
    assert!(second.unchanged(pull, Some(&first), &merged).is_none());
    assert!(second.unchanged(issue, Some(&first), &seen).is_some());
    Ok(())
}

#[test]
fn an_open_pr_with_a_renamed_label_requires_a_full_read() -> Result<()> {
    let repo = ForgeRepo::parse("https://forge.example/team/repo")?;
    let pull = ItemNumber::Pr(PullNumber::new(5));
    let mut row = json!({"number":5,"title":"Fix","state":"open","labels":[{"name":"old"}],
        "head":{"ref":"topic","sha":"abc"},"base":{"ref":"main","sha":"base"}});
    let current = repo.kind().current(&repo, ItemKind::Pr, 5, &row)?;
    let mut seen = Snapshot::pull(&repo, &current);
    seen.record_checks(&current, Ok(vec![]));
    let mut changes = Changes::default();
    changes.record(&repo, Source::OpenPulls, &row)?;
    assert!(changes.unchanged(pull, None, &seen).is_some());
    row["labels"][0]["name"] = json!("new");
    changes.record(&repo, Source::OpenPulls, &row)?;
    assert!(changes.unchanged(pull, None, &seen).is_none());
    Ok(())
}
