use std::fs;

use super::*;
use crate::daemon::{FindingThread, ThreadRecords as _};
use crate::reviews::Severity;
use crate::reviews::{InfluenceKind, ReviewId, ReviewTarget};
use crate::stand_in::Fixture;
use crate::store::{Commits, Submitted};
use crate::test_support::{commit, git, git_with_identity};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::item_numbers::ItemNumber;
use shoal_protocol::threads::Outcome;
use shoal_protocol::time::UnixTime;
use shoal_store::test_support::seeds;

const REVIEWER: &str = "reviewer";

async fn fixture() -> Fixture {
    let fixture = Fixture::new(tempfile::tempdir().unwrap(), "").await;
    (fixture.reviews.store)
        .write(|tx| {
            let mut reviewer = shoal_protocol::test_support::workspace(
                REVIEWER,
                "repo",
                REVIEWER,
                "/reviewer".as_ref(),
            );
            reviewer.number = 2.into();
            seeds::workspace(tx, &reviewer)?;
            Ok(())
        })
        .await
        .unwrap();
    fixture
}

impl Fixture {
    /// Commit `file` to the workspace's branch; its new HEAD.
    fn commit_file(&self, file: &str) -> CommitId {
        fs::write(self.workspace.path.join(file), format!("{file}\n")).unwrap();
        commit(&self.workspace.path, file);
        git(&self.workspace.path, &["rev-parse", "HEAD"])
            .trim()
            .into()
    }

    /// The commit the workspace's branch starts from.
    async fn base(&self) -> CommitId {
        let worktrees = crate::daemon::Daemon::worktrees(&*self.daemon);
        worktrees.diff_base(&self.workspace.id).await.unwrap()
    }

    /// A review of `head` by the reviewer, requested and not yet
    /// submitted.
    async fn requested(&self, head: &CommitId) -> ReviewId {
        let base = self.base().await;
        let (workspace, head) = (self.workspace.id.clone(), head.clone());
        (self.reviews.store)
            .write(move |tx| {
                let reviewer = (&SpaceId::from(REVIEWER), &"claude".into());
                let commits = Commits {
                    head: &head,
                    base: &base,
                };
                let target = ReviewTarget::Workspace;
                store::request(
                    tx,
                    &workspace,
                    &target,
                    reviewer,
                    commits,
                    UnixTime::from_seconds(1),
                )
            })
            .await
            .unwrap()
    }

    /// Submit review `id` without findings.
    async fn submit_review(&self, id: ReviewId) {
        let (records, workspace) = (self.records.clone(), self.workspace.id.clone());
        let moved = (self.reviews.store)
            .write(move |tx| {
                let submitted = Submitted {
                    commits: None,
                    summary: Some("No findings."),
                    approve: false,
                };
                store::submit(
                    tx,
                    &*records,
                    id,
                    &workspace,
                    &submitted,
                    UnixTime::from_seconds(2),
                )
            })
            .await
            .unwrap();
        assert_eq!(moved, shoal_store::transitions::Transition::Moved);
    }

    /// What the ready gate says of `head`: none when it lets it through,
    /// else its refusal.
    async fn refusal(&self, head: &CommitId) -> Option<String> {
        let checked =
            (self.reviews).check_reviewed(&*self.daemon, &self.workspace, Gate::Ready, head);
        checked.await.err().map(|error| error.to_string())
    }
}

#[tokio::test]
async fn a_review_the_reviewed_agent_messaged_leaves_its_commit_unattested() {
    let fixture = fixture().await;
    let head = fixture.commit_file("login");
    let review = fixture.requested(&head).await;
    let (agent, reviewer) = (
        Caller::of_space(fixture.workspace.id.clone()),
        REVIEWER.into(),
    );
    let influenced =
        (fixture.reviews).record_influence_on(&agent, &reviewer, InfluenceKind::Message);
    influenced.await.unwrap();
    fixture.submit_review(review).await;

    let refusal = fixture
        .refusal(&head)
        .await
        .expect("an influenced review attests nothing");
    assert!(refusal.contains("shoal review request"), "{refusal}");
    assert!(refusal.contains("message by"), "{refusal}");
    let shown = fixture
        .reviews
        .review(&*fixture.daemon, review)
        .await
        .unwrap();
    assert_eq!(shown.influences.len(), 1, "{shown:?}");
}

#[tokio::test]
async fn the_users_vouch_covers_the_influences_before_it() {
    let fixture = fixture().await;
    let head = fixture.commit_file("login");
    let review = fixture.requested(&head).await;
    let (agent, reviewer) = (
        Caller::of_space(fixture.workspace.id.clone()),
        REVIEWER.into(),
    );
    let influence =
        || (fixture.reviews).record_influence_on(&agent, &reviewer, InfluenceKind::Message);
    influence().await.unwrap();
    fixture.submit_review(review).await;
    let vouched = fixture.reviews.vouch(&*fixture.daemon, review, false);
    assert!(!vouched.await.unwrap().steered());
    assert_eq!(fixture.refusal(&head).await, None);

    // The reviewer still writes no review, so a later influence counts
    // against none.
    influence().await.unwrap();
    assert_eq!(fixture.refusal(&head).await, None);
    let withdrawn = fixture.reviews.vouch(&*fixture.daemon, review, true);
    assert!(withdrawn.await.unwrap().steered());
    assert!(fixture.refusal(&head).await.is_some());
}

impl Fixture {
    /// Open a blocker finding of review `id` from the reviewer; its number.
    async fn blocker(&self, id: ReviewId) -> ItemNumber {
        let (records, workspace) = (self.records.clone(), self.workspace.id.clone());
        let thread = (self.reviews.store)
            .write(move |tx| {
                let finding = FindingThread {
                    review: id,
                    reviewer: &REVIEWER.into(),
                    workspace: &workspace,
                    severity: Severity::Blocker,
                    title: "Unbounded retries",
                    body: "Cap them.",
                    code: &[],
                };
                records.open_finding(tx, &finding)
            })
            .await
            .unwrap();
        let threads = self.records.threads.lock().unwrap();
        (threads.iter().find(|open| open.id == thread))
            .unwrap()
            .number
    }
}

#[tokio::test]
async fn an_agent_that_argues_with_a_submitted_reviews_reviewer_leaves_it_unattested() {
    let fixture = fixture().await;
    let head = fixture.commit_file("login");
    let review = fixture.requested(&head).await;
    let finding = fixture.blocker(review).await;
    fixture.submit_review(review).await;
    let (agent, reviewer) = (
        Caller::of_space(fixture.workspace.id.clone()),
        REVIEWER.into(),
    );
    let argued = (fixture.reviews).record_influence_on(&agent, &reviewer, InfluenceKind::Message);
    argued.await.unwrap();
    fixture.records.resolve(finding, Some(Outcome::Fixed));
    let refusal = fixture
        .refusal(&head)
        .await
        .expect("an argued review attests nothing");
    assert!(refusal.contains("message by"), "{refusal}");
}

#[tokio::test]
async fn what_the_user_tells_a_reviewer_leaves_its_review_attesting() {
    let fixture = fixture().await;
    let head = fixture.commit_file("login");
    let review = fixture.requested(&head).await;
    let reviewer = REVIEWER.into();
    let told =
        (fixture.reviews).record_influence_on(Caller::root(), &reviewer, InfluenceKind::Message);
    told.await.unwrap();
    fixture.submit_review(review).await;
    assert_eq!(fixture.refusal(&head).await, None);
}

#[tokio::test]
async fn a_review_carries_over_to_a_rebase_that_only_replays_its_commits() {
    let fixture = fixture().await;
    let reviewed = fixture.commit_file("login");
    let review = fixture.requested(&reviewed).await;
    fixture.submit_review(review).await;

    let checkout = fixture.root.path().join("repo");
    fs::write(checkout.join("elsewhere"), "elsewhere\n").unwrap();
    commit(&checkout, "elsewhere");
    git_with_identity(&fixture.workspace.path, &["rebase", "-q", "main"]);
    let rebased: CommitId = git(&fixture.workspace.path, &["rev-parse", "HEAD"])
        .trim()
        .into();
    assert_ne!(rebased, reviewed);
    assert_eq!(fixture.refusal(&rebased).await, None);

    let extended = fixture.commit_file("logout");
    let refusal = fixture
        .refusal(&extended)
        .await
        .expect("new work needs a review");
    assert!(refusal.contains("shoal review request"), "{refusal}");
}
