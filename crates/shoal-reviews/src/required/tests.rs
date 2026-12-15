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
use shoal_protocol::reviews::{RequestTarget, ReviewRequest};
use shoal_protocol::threads::Outcome;
use shoal_protocol::time::UnixTime;
use shoal_store::test_support::seeds;

const REVIEWER: &str = "reviewer";

async fn fixture() -> Fixture {
    fixture_with("").await
}

/// The fixture under the global `config`, with the reviewer's workspace.
async fn fixture_with(config: &str) -> Fixture {
    let fixture = Fixture::new(tempfile::tempdir().unwrap(), config).await;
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

    /// Ask the reviewer for a review of the workspace's HEAD: the reviews
    /// the request recorded, one per commit it sent under `unit =
    /// "commit"`, oldest first.
    async fn request_review(&self) -> Vec<Review> {
        let request = ReviewRequest {
            target: RequestTarget::Space {
                space: self.selector(),
            },
            agent: Some("claude".into()),
            model: Default::default(),
            fresh: false,
        };
        let requested = self.reviews.request(&*self.daemon, Caller::root(), request);
        let lead = requested.await.unwrap().review.id;
        let records = self.records.clone();
        (self.reviews.store)
            .read(move |db| store::series_of(db, &*records, lead))
            .await
            .unwrap()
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

/// The head of the fixture's workspace.
fn head_of(fixture: &Fixture) -> CommitId {
    git(&fixture.workspace.path, &["rev-parse", "HEAD"])
        .trim()
        .into()
}

#[tokio::test]
async fn a_series_gets_a_review_per_commit_and_a_change_sends_back_only_its_commit() {
    let fixture = fixture_with("[review]\nunit = 'commit'\n").await;
    for file in ["one", "two", "three", "four", "five"] {
        fixture.commit_file(file);
    }
    let head = head_of(&fixture);
    let series = fixture.request_review().await;
    let subjects: Vec<&str> = (series.iter())
        .filter_map(|review| Some(review.part.as_ref()?.subject.as_str()))
        .collect();
    assert_eq!(subjects, ["one", "two", "three", "four", "five"]);
    let refusal = fixture.refusal(&head).await.unwrap_or_default();
    assert!(refusal.contains("waits for review"), "{refusal}");
    for review in &series {
        fixture.submit_review(review.id).await;
    }
    assert_eq!(fixture.refusal(&head).await, None);

    // A new version of the series changes its third commit only.
    let commits: Vec<&str> = (series.iter())
        .filter_map(|review| Some(review.head.as_ref()?.as_str()))
        .collect();
    let worktree = &fixture.workspace.path;
    git(worktree, &["reset", "-q", "--hard", commits[1]]);
    fs::write(worktree.join("three"), "three, changed\n").unwrap();
    commit(worktree, "three");
    git_with_identity(worktree, &["cherry-pick", commits[3], commits[4]]);
    let pushed = head_of(&fixture);
    let refusal = fixture.refusal(&pushed).await.unwrap_or_default();
    assert!(refusal.contains("needs a finished review"), "{refusal}");

    let again = fixture.request_review().await;
    let sent: Vec<&str> = (again.iter())
        .filter_map(|review| Some(review.part.as_ref()?.subject.as_str()))
        .collect();
    assert_eq!(sent, ["three"]);
    for review in &again {
        fixture.submit_review(review.id).await;
    }
    assert_eq!(fixture.refusal(&pushed).await, None);
}

#[tokio::test]
async fn a_commit_s_open_finding_keeps_its_series_unattested() {
    let fixture = fixture_with("[review]\nunit = 'commit'\n").await;
    fixture.commit_file("one");
    fixture.commit_file("two");
    let head = head_of(&fixture);
    let series = fixture.request_review().await;
    let first = series
        .first()
        .expect("a series of two commits has a first review");
    fixture.blocker(first.id).await;
    for review in &series {
        fixture.submit_review(review.id).await;
    }
    let refusal = fixture.refusal(&head).await.unwrap_or_default();
    assert!(
        refusal.contains(&format!("{} of", first.selector())) && refusal.contains("unresolved"),
        "{refusal}"
    );
}

#[tokio::test]
async fn an_influence_while_a_series_is_written_touches_each_review_left_to_submit() {
    let fixture = fixture_with("[review]\nunit = 'commit'\n").await;
    fixture.commit_file("one");
    fixture.commit_file("two");
    let head = head_of(&fixture);
    let series = fixture.request_review().await;
    let (first, rest) = series.split_first().expect("a review of each commit");
    fixture.submit_review(first.id).await;
    let (agent, reviewer) = (
        Caller::of_space(fixture.workspace.id.clone()),
        REVIEWER.into(),
    );
    let influenced =
        (fixture.reviews).record_influence_on(&agent, &reviewer, InfluenceKind::Message);
    influenced.await.unwrap();
    for review in rest {
        fixture.submit_review(review.id).await;
    }
    let refusal = fixture.refusal(&head).await.unwrap_or_default();
    assert!(refusal.contains("message by"), "{refusal}");
}

#[test]
fn a_series_starts_from_the_base_its_newest_request_recorded() {
    let part = |id: i64, series: &str, base: &str| -> Review {
        let mut review: Review = serde_json::from_value(serde_json::json!({
            "id": id, "number": 1, "workspace_id": "reviewer", "workspace": "review",
            "target": {"kind": "workspace"},
            "author": {"by": "reviewer", "space": {"id": "reviewer"}, "agent": "claude"},
            "state": "finished", "created_at": 0, "head": "c1", "base": "c0",
        }))
        .unwrap();
        review.part = Some(crate::reviews::CommitPart {
            series: series.into(),
            base: base.into(),
            lead: ReviewId(id),
            position: 1,
            count: 1,
            subject: "One".to_owned(),
            patch_id: "p1".to_owned(),
        });
        review
    };
    let reviews = [
        part(1, "h1", "old"),
        part(2, "h1", "new"),
        part(3, "h2", "other"),
    ];
    assert_eq!(series_base(&reviews, &"h1".into()), Some(&"new".into()));
    assert_eq!(series_base(&reviews, &"h3".into()), None);
    // A PR's whole change, reviewed without a workspace, records its base.
    let mut whole = part(4, "c1", "unused");
    whole.part = None;
    let reviews = [part(1, "h1", "old"), whole];
    assert_eq!(series_base(&reviews, &"c1".into()), Some(&"c0".into()));
    assert_eq!(series_base(&reviews, &"h1".into()), Some(&"old".into()));
}

#[tokio::test]
async fn a_series_that_shrinks_to_one_reviewed_commit_keeps_its_review() {
    let fixture = fixture_with("[review]\nunit = 'commit'\n").await;
    let first = fixture.commit_file("one");
    fixture.commit_file("two");
    for review in fixture.request_review().await {
        fixture.submit_review(review.id).await;
    }
    git(
        &fixture.workspace.path,
        &["reset", "-q", "--hard", first.as_str()],
    );
    assert_eq!(fixture.refusal(&first).await, None);
}
