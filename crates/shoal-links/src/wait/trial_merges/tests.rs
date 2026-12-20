use serde_json::json;
use shoal_core::test_support::{commit_as, git};
use shoal_forge::updates::Snapshot;
use shoal_forge_types::updates::{SnapshotState, UpdateKind};
use shoal_ids::space_ids::SpaceId;

use crate::stand_in::fixture::{Fixture, stored, unserved_item};

struct Watching {
    fixture: Fixture,
    id: SpaceId,
    pr: &'static str,
    start: String,
}

async fn watching() -> Watching {
    let pr: &'static str = unserved_item("pulls/1").leak();
    let mut fixture = Fixture::new("").await;
    let id = fixture.workspace("workspace", "fix").await.id;
    fixture.watch(&id, pr).await;
    fixture.origin("https://forge.example/team/repo");
    let start = git(&fixture.checkout, &["rev-parse", "HEAD"])
        .trim()
        .to_owned();
    Watching {
        fixture,
        id,
        pr,
        start,
    }
}

impl Watching {
    fn commit_on(&self, start: &str, file: &str, text: &str) -> String {
        let checkout = &self.fixture.checkout;
        git(checkout, &["checkout", "-q", "--detach", start]);
        std::fs::write(checkout.join(file), text).unwrap();
        commit_as(checkout, file, text);
        git(checkout, &["rev-parse", "HEAD"]).trim().to_owned()
    }

    fn fetch_main(&self, tip: &str) {
        let fetched = ["update-ref", "refs/remotes/origin/main", tip];
        git(&self.fixture.checkout, &fetched);
    }

    async fn observe(&self, head: &str, base: &str) -> Vec<UpdateKind> {
        let observed = vec![(self.pr.to_owned(), not_mergeable(head, base))];
        let recorded = self.fixture.record_pr_activity(&self.id, observed);
        let updates = recorded.await.unwrap();
        updates.iter().map(|update| update.kind).collect()
    }
}

fn not_mergeable(head: &str, base: &str) -> Snapshot {
    stored(
        SnapshotState::Open,
        json!({"comments": {}, "checks": {}, "errors": {}, "head": head, "base": base,
            "conflict": true, "conflict_at": {"head": head, "base": base},
            "details": {"title": "Fix", "body": "", "labels": [], "assignees": [],
                "draft": false, "base": "main"}}),
    )
}

#[tokio::test]
async fn a_not_mergeable_pr_whose_commits_merge_cleanly_reports_no_conflict() {
    let watching = watching().await;
    let base = watching.commit_on(&watching.start, "tracked", "main\n");
    let clean = watching.commit_on(&watching.start, "other", "topic\n");
    let conflicting = watching.commit_on(&watching.start, "tracked", "topic\n");
    watching.fetch_main(&base);
    assert_eq!(watching.observe(&clean, &base).await, []);
    assert_eq!(watching.observe(&clean, &base).await, []);
    assert_eq!(
        watching.observe(&conflicting, &base).await,
        [UpdateKind::MergeConflict]
    );
}

#[tokio::test]
async fn a_clean_merge_with_an_older_base_leaves_the_conflict_to_the_next_poll() {
    let watching = watching().await;
    let older = watching.commit_on(&watching.start, "tracked", "main\n");
    let tip = watching.commit_on(&older, "tracked", "newer main\n");
    let clean = watching.commit_on(&watching.start, "other", "topic\n");
    watching.fetch_main(&tip);
    assert_eq!(watching.observe(&clean, &older).await, []);
    assert_eq!(
        watching.observe(&clean, &older).await,
        [UpdateKind::MergeConflict]
    );
}

#[tokio::test]
async fn a_conflict_at_unfetched_commits_asks_for_one_sync() {
    let watching = watching().await;
    let unfetched = "0123456789abcdef0123456789abcdef01234567";
    assert_eq!(watching.observe(unfetched, &watching.start).await, []);
    let confirmed = watching.observe(unfetched, &watching.start).await;
    assert_eq!(confirmed, [UpdateKind::MergeConflict]);
    let requests = watching.fixture.daemon.sync_requests.lock().unwrap();
    assert_eq!(requests.len(), 1, "{requests:?}");
}
