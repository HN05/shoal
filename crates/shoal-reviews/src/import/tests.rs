use shoal_protocol::reviews::{Author, Verdict};

use super::*;
use crate::forge::numbers::CommentId;
use crate::stand_in::reviewed::{PULL, reviewed_fixture};

const AGENT: &str = "shoal-bot";

fn comment(id: u64, thread: u64) -> ReviewComment {
    ReviewComment {
        id: CommentId::new(id),
        post: None,
        thread: CommentId::new(thread),
        author: "ann".into(),
        created_at: String::new(),
        path: "login".into(),
        line: Some(2),
        body: format!("Why this, in comment {id}?"),
        resolved: Some(false),
        resolver: None,
        reactions: Vec::new(),
    }
}

fn review(author: &str, state: SubmittedReviewState, body: &str) -> ForgeReview {
    ForgeReview {
        author: author.into(),
        state,
        submitted_at: format!("{author} {body}"),
        commit: None,
        body: body.into(),
        comments: Vec::new(),
    }
}

/// `fixture` after a first read of the PR, which held no reviews, and with
/// the PR's forge then holding `reviews`.
async fn read_once(
    fixture: &crate::stand_in::Fixture,
    reviews: Vec<ForgeReview>,
    user: Option<&str>,
) {
    let read = |reviews| ForgeThreads {
        reviews,
        agent: AGENT.into(),
        user: user.map(Into::into),
        resolves: true,
    };
    *fixture.recorded.forge_threads.lock().unwrap() = read(Vec::new());
    let pull: ItemRef = PULL.parse().unwrap();
    let owner = &fixture.workspace.id;
    (fixture
        .reviews
        .sync_pull(&*fixture.daemon, owner, &pull)
        .await)
        .unwrap();
    fixture.reviews.forge_reads.lock().unwrap().clear();
    *fixture.recorded.forge_threads.lock().unwrap() = read(reviews);
}

#[test]
fn people_s_reviews_import_once_each_and_shoal_s_own_never() {
    let mut commented = review("ann", SubmittedReviewState::Commented, "");
    commented.comments = vec![comment(20, 20), comment(21, 20)];
    let reviews = [
        review(AGENT, SubmittedReviewState::Commented, "Ours"),
        review("bob", SubmittedReviewState::Approved, ""),
        commented,
        review("cid", SubmittedReviewState::Commented, ""),
        review("dee", SubmittedReviewState::Dismissed, "Withdrawn"),
        review("eve", SubmittedReviewState::ChangesRequested, "Fix it"),
    ];
    let known = [key(&reviews[5])];
    let found = imports(&reviews, (AGENT, Some("Bob")), &known);
    let authors: Vec<(&str, bool)> = (found.iter())
        .map(|import| (import.review.author.as_str(), import.user))
        .collect();
    assert_eq!(authors, [("bob", true), ("ann", false)]);
    let started: Vec<u64> = found[1]
        .started
        .iter()
        .map(|comment| comment.id.get())
        .collect();
    assert_eq!(started, [20]);
}

#[test]
fn a_person_s_later_verdict_without_a_time_imports_too() {
    let verdict = |state| ForgeReview {
        submitted_at: String::new(),
        ..review("ann", state, "")
    };
    let approved = [verdict(SubmittedReviewState::Approved)];
    let known: Vec<String> = (imports(&approved, (AGENT, None), &[]).into_iter())
        .map(|import| import.key)
        .collect();
    let changed = [verdict(SubmittedReviewState::ChangesRequested)];
    assert_eq!(imports(&changed, (AGENT, None), &known).len(), 1);
    assert!(imports(&approved, (AGENT, None), &known).is_empty());
}

#[tokio::test]
async fn a_forge_review_imports_with_a_thread_per_line_comment_linked_to_it() {
    let fixture = reviewed_fixture().await;
    let path = &fixture.workspace.path;
    std::fs::write(path.join("login"), "one\ntwo\n").unwrap();
    crate::test_support::commit(path, "login");
    let mut commented = review("ann", SubmittedReviewState::ChangesRequested, "Two points.");
    commented.comments = vec![comment(20, 20)];
    read_once(&fixture, vec![commented], None).await;
    let pull: ItemRef = PULL.parse().unwrap();
    let owner = &fixture.workspace.id;
    fixture
        .reviews
        .sync_pull(&*fixture.daemon, owner, &pull)
        .await
        .unwrap();
    fixture.reviews.forge_reads.lock().unwrap().clear();
    fixture
        .reviews
        .sync_pull(&*fixture.daemon, owner, &pull)
        .await
        .unwrap();

    let reviews = fixture
        .reviews
        .oldest_first(&fixture.workspace)
        .await
        .unwrap();
    let [imported] = reviews.as_slice() else {
        panic!("one review is imported: {reviews:?}");
    };
    let login = "ann".to_owned();
    assert_eq!(imported.author, Author::Forge { login, user: false });
    assert_eq!(imported.verdict, Some(Verdict::RequestChanges));
    assert_eq!(imported.summary.as_deref(), Some("Two points."));
    let [thread] = imported.threads.as_slice() else {
        panic!("one thread is opened: {:?}", imported.threads);
    };
    assert!(
        thread.posts[0]
            .post
            .text
            .starts_with("**ann** on the forge"),
        "{thread:?}"
    );
    let links = crate::sync::records::of_pull(&fixture.reviews.store.state(), &pull);
    let linked: Vec<(i64, Option<u64>)> = (links.iter())
        .map(|link| (link.thread, link.forge.comment().map(CommentId::get)))
        .collect();
    assert_eq!(linked, [(thread.id, Some(20))]);
    assert!(!imported.covers(), "its comment is open");
}

#[test]
fn a_review_on_the_forge_covers_its_commit_only_from_the_user() {
    let forge = |user: bool, (verdict, comments)| {
        let login = "ann".to_owned();
        let author = Author::Forge { login, user };
        let finished = crate::reviews::ReviewState::Finished;
        crate::reviews::Review {
            verdict,
            ..crate::attestation::fixtures::review(1, author, finished, (comments, comments))
        }
    };
    let (approval, resolved) = ((Some(Verdict::Approve), 0), (None, 1));
    assert!(forge(true, approval).covers());
    assert!(forge(true, resolved).covers());
    assert!(!forge(false, approval).covers());
    assert!(!forge(false, resolved).covers());
}

#[tokio::test]
async fn an_imported_thread_resolved_on_the_forge_is_dismissed_not_reopened() {
    let fixture = reviewed_fixture().await;
    let path = &fixture.workspace.path;
    std::fs::write(path.join("login"), "one\ntwo\n").unwrap();
    crate::test_support::commit(path, "login");
    let mut resolved = comment(20, 20);
    (resolved.resolved, resolved.resolver) = (Some(true), Some("ann".into()));
    let mut commented = review("ann", SubmittedReviewState::Commented, "One point.");
    commented.comments = vec![resolved];
    read_once(&fixture, vec![commented], None).await;
    let pull: ItemRef = PULL.parse().unwrap();
    let owner = &fixture.workspace.id;
    for _ in 0..2 {
        fixture.reviews.forge_reads.lock().unwrap().clear();
        fixture
            .reviews
            .sync_pull(&*fixture.daemon, owner, &pull)
            .await
            .unwrap();
    }
    let thread = fixture.records.threads.lock().unwrap()[0].clone();
    let outcome = thread.resolution.map(|resolution| resolution.outcome);
    let login = "ann".to_owned();
    assert_eq!(
        outcome,
        Some(shoal_protocol::threads::Outcome::Dismissed { login })
    );
    assert!(fixture.recorded.thread_changes.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_forge_review_without_its_commit_covers_none() {
    let fixture = reviewed_fixture().await;
    let approval = review("bob", SubmittedReviewState::Approved, "");
    read_once(&fixture, vec![approval], Some("bob")).await;
    let pull: ItemRef = PULL.parse().unwrap();
    let owner = &fixture.workspace.id;
    fixture
        .reviews
        .sync_pull(&*fixture.daemon, owner, &pull)
        .await
        .unwrap();
    let reviews = fixture
        .reviews
        .oldest_first(&fixture.workspace)
        .await
        .unwrap();
    let [imported] = reviews.as_slice() else {
        panic!("one review is imported: {reviews:?}");
    };
    assert_eq!(imported.head, None);
}

#[tokio::test]
async fn reviews_the_pr_held_at_its_first_read_never_import() {
    let fixture = reviewed_fixture().await;
    let earlier = review("bot", SubmittedReviewState::Commented, "Old findings.");
    *fixture.recorded.forge_threads.lock().unwrap() = ForgeThreads {
        reviews: vec![earlier.clone()],
        agent: AGENT.into(),
        user: None,
        resolves: true,
    };
    let pull: ItemRef = PULL.parse().unwrap();
    let owner = &fixture.workspace.id;
    let later = review("ann", SubmittedReviewState::Commented, "A new point.");
    for reviews in [vec![earlier.clone()], vec![earlier, later]] {
        fixture.recorded.forge_threads.lock().unwrap().reviews = reviews;
        fixture.reviews.forge_reads.lock().unwrap().clear();
        (fixture
            .reviews
            .sync_pull(&*fixture.daemon, owner, &pull)
            .await)
            .unwrap();
    }
    let reviews = (fixture.reviews.oldest_first(&fixture.workspace).await).unwrap();
    let authors: Vec<String> = reviews.iter().map(|review| review.author.label()).collect();
    assert_eq!(authors, ["ann on the forge"]);
}
