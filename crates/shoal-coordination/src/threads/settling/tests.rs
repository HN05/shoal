use shoal_protocol::references::WrittenIn;
use shoal_protocol::reviews::ReviewId;
use shoal_protocol::threads::{Answer as Answering, OutcomeKind, Resolving, ThreadNumber};

use super::*;
use crate::stand_in::Fixture;
use crate::threads::tests::{Tree, caller, finding_of, full, tree};

pub(super) fn settlings() -> Vec<StoredSettling> {
    let settlings = serde_json::json!([
        {
            "thread_id": 4, "post_id": 9, "proposer": "work",
            "outcome": {"outcome": "wont-fix", "reason": "Only tests call it"},
        },
        {
            "thread_id": 5, "post_id": 10, "proposer": "work",
            "outcome": {"outcome": "false-positive", "reason": "The caller checks it"},
        },
        {
            "thread_id": 6, "post_id": 11, "proposer": "work",
            "outcome": {"outcome": "deferred", "issue": "#12"},
        },
        {
            "thread_id": 7, "post_id": 12, "proposer": "work",
            "outcome": {"outcome": "withdrawn", "reason": "The code went"},
        },
        {
            "thread_id": 8, "post_id": 13, "proposer": "work",
            "outcome": {"outcome": "withdrawn"},
        },
    ]);
    serde_json::from_value(settlings).unwrap()
}

async fn blocker(tree: &Tree, severity: Severity) -> Thread {
    finding_of(&tree.fixture, &tree.child, &tree.sibling, severity).await
}

fn wont_fix() -> Resolving {
    Resolving {
        outcome: Some(OutcomeKind::WontFix),
        reason: Some("Only tests call it".into()),
        ..Resolving::default()
    }
}

async fn resolve(fixture: &Fixture, by: &Caller, thread: &Thread, resolving: Resolving) -> Thread {
    let resolved = fixture
        .coordination
        .resolve_thread(&**fixture, by, full(thread), resolving);
    resolved.await.unwrap()
}

async fn answer(fixture: &Fixture, by: &Caller, thread: ThreadNumber, action: &str) -> Thread {
    let post = NewPost {
        answer: Some(Answering {
            action: action.to_owned(),
            ..Answering::default()
        }),
        ..NewPost::default()
    };
    let posted = fixture.coordination.post_to_thread(
        &**fixture,
        by,
        thread,
        post,
        Vec::new(),
        Vec::new(),
        Vec::new(),
        &WrittenIn::HERE,
    );
    posted.await.unwrap()
}

#[test]
fn only_the_holders_disputed_settling_of_a_reviewers_blocker_waits() {
    let thread = |severity: &str, reviewer: bool| -> Thread {
        serde_json::from_value(serde_json::json!({
            "id": 1, "space_number": 2, "item": 1, "space_id": "w1", "space": "cache",
            "kind": "review", "finding": {"severity": severity, "review": 1, "reviewer": reviewer},
            "name": "Unchecked index", "opener": "space",
            "holder": {"kind": "space", "id": "w1"}, "created_at": 0,
        }))
        .unwrap()
    };
    let wont_fix = Outcome::WontFix {
        reason: "Only tests call it".into(),
    };
    let blocker = thread("blocker", true);
    assert!(needs_agreement(&blocker, Side::Holder, &wont_fix, false));
    assert!(
        !needs_agreement(&blocker, Side::Holder, &wont_fix, true),
        "the user's"
    );
    assert!(!needs_agreement(&blocker, Side::Opener, &wont_fix, false));
    assert!(!needs_agreement(
        &blocker,
        Side::Holder,
        &Outcome::Fixed,
        false
    ));
    let withdrawn = Outcome::Withdrawn { reason: None };
    assert!(needs_agreement(&blocker, Side::Holder, &withdrawn, false));
    assert!(!needs_agreement(
        &thread("should-fix", true),
        Side::Holder,
        &wont_fix,
        false
    ));
    assert!(!needs_agreement(
        &thread("blocker", false),
        Side::Holder,
        &wont_fix,
        false
    ));
}

#[test]
fn an_answer_names_its_action() {
    assert_eq!(Answer::of("agree"), Some(Answer::Agree));
    assert_eq!(Answer::of("disagree"), Some(Answer::Disagree));
    assert_eq!(Answer::of("1"), None);
}

#[tokio::test]
async fn a_disputed_blocker_stays_open_until_its_reviewer_agrees() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let thread = blocker(&tree, Severity::Blocker).await;
    let proposed = resolve(fixture, &caller(&tree.child), &thread, wont_fix()).await;
    assert!(proposed.is_open());
    let settling = proposed
        .settling
        .clone()
        .expect("the holder's outcome waits");
    let surface = proposed.surface_from(Side::Holder).map(|post| post.id);
    assert_eq!(surface, Some(settling.post));

    let agreed = answer(fixture, &caller(&tree.sibling), full(&thread), "agree").await;
    let outcome = agreed.resolution.map(|resolution| resolution.outcome);
    assert_eq!(outcome, Some(settling.outcome.outcome()));
    assert_eq!(agreed.settling, None);
    assert_eq!(fixture.agreements(), [ReviewId(1)]);
}

#[tokio::test]
async fn a_disagreement_keeps_the_blocker_open_without_its_proposal() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let thread = blocker(&tree, Severity::Blocker).await;
    resolve(fixture, &caller(&tree.child), &thread, wont_fix()).await;
    let disagreed = answer(fixture, &caller(&tree.sibling), full(&thread), "disagree").await;
    assert!(disagreed.is_open());
    assert_eq!(disagreed.settling, None);
    assert_eq!(fixture.agreements(), []);
}

#[tokio::test]
async fn the_user_agrees_for_the_reviewer_and_settles_alone() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let thread = blocker(&tree, Severity::Blocker).await;
    resolve(fixture, &caller(&tree.child), &thread, wont_fix()).await;
    let agreed = answer(fixture, Caller::root(), full(&thread), "agree").await;
    assert!(!agreed.is_open());
    assert_eq!(
        fixture.agreements(),
        [],
        "the user's agreement steers no review"
    );

    let other = blocker(&tree, Severity::Blocker).await;
    let settled = resolve(fixture, Caller::root(), &other, wont_fix()).await;
    assert!(!settled.is_open());
    assert_eq!(settled.settling, None);
}

#[tokio::test]
async fn a_disputed_finding_below_a_blocker_resolves_at_once() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let thread = blocker(&tree, Severity::ShouldFix).await;
    let resolved = resolve(fixture, &caller(&tree.child), &thread, wont_fix()).await;
    assert!(!resolved.is_open());
}

/// The package of a moving workspace already carries the finding.
#[tokio::test]
async fn a_moving_workspace_proposes_no_settlement() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let thread = blocker(&tree, Severity::Blocker).await;
    fixture.start_moving(&tree.child.id);

    let refused = fixture
        .coordination
        .resolve_thread(&**fixture, &caller(&tree.child), full(&thread), wont_fix())
        .await
        .unwrap_err();

    let reason = crate::refusal::Reason::of(&refused);
    assert_eq!(
        reason,
        Some(crate::refusal::Reason::MoveInProgress),
        "{refused:#}"
    );
    let kept = fixture.coordination.thread_by_id(thread.id).await.unwrap();
    assert_eq!(kept.unwrap().posts.len(), thread.posts.len());
}
