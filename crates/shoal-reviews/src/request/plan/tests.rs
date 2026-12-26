use super::*;
use crate::reviews::ReviewTarget;

fn found(state: ReviewState, head: &str) -> ReviewerRow {
    ReviewerRow {
        id: ReviewId(4),
        selector: crate::reviews::selector(Some(shoal_ids::space_ids::SpaceNumber::new(3)), 2),
        lead: ReviewId(4),
        reviewer: "reviewer".into(),
        agent: crate::agent::Agent::unchecked("claude".into()),
        target: ReviewTarget::Workspace,
        state,
        head: Some(head.into()),
        influenced: false,
    }
}

#[test]
fn a_live_reviewer_that_ended_its_review_is_woken() {
    let ended = [ReviewState::Finished, ReviewState::Cancelled];
    for state in ended {
        let planned = plan(
            Some(&found(state, "one")),
            Presence::Present,
            false,
            &"two".into(),
        );
        assert_eq!(
            planned.unwrap(),
            Plan::Wake {
                reviewer: "reviewer".into()
            },
            "{state}"
        );
    }
}

#[test]
fn a_new_reviewer_starts_without_a_live_one_or_when_asked_for() {
    let head = "two".into();
    let finished = found(ReviewState::Finished, "one");
    assert_eq!(
        plan(None, Presence::Absent, false, &head).unwrap(),
        Plan::Start
    );
    assert_eq!(
        plan(Some(&finished), Presence::Absent, false, &head).unwrap(),
        Plan::Start
    );
    assert_eq!(
        plan(Some(&finished), Presence::Present, true, &head).unwrap(),
        Plan::Start
    );
    let writing = found(ReviewState::Pending, "one");
    assert_eq!(
        plan(Some(&writing), Presence::Present, true, &head).unwrap(),
        Plan::Start
    );
}

#[test]
fn a_reviewer_still_writing_answers_for_its_commit_and_refuses_another() {
    let writing = found(ReviewState::Pending, "one");
    assert_eq!(
        plan(Some(&writing), Presence::Present, false, &"one".into()).unwrap(),
        Plan::Reviewing {
            review: ReviewId(4)
        }
    );
    let refused = plan(Some(&writing), Presence::Present, false, &"two".into()).unwrap_err();
    assert!(
        refused
            .to_string()
            .contains("shoal review cancel s3/review2"),
        "{refused}"
    );
}

#[test]
fn an_influenced_reviewer_is_never_woken_again() {
    for (state, head) in [
        (ReviewState::Finished, "one"),
        (ReviewState::Pending, "two"),
    ] {
        let influenced = ReviewerRow {
            influenced: true,
            ..found(state, "two")
        };
        let planned = plan(Some(&influenced), Presence::Present, false, &head.into()).unwrap();
        assert_eq!(planned, Plan::Start, "{state}");
    }
}

#[test]
fn a_reviewer_still_creating_its_worktree_gives_a_new_review_to_a_new_reviewer() {
    let head = "two".into();
    for state in [ReviewState::Finished, ReviewState::Cancelled] {
        let ended = found(state, "one");
        let planned = plan(Some(&ended), Presence::Creating, false, &head);
        assert_eq!(planned.unwrap(), Plan::Start, "{state}");
    }
    let writing = found(ReviewState::Pending, "two");
    let planned = plan(Some(&writing), Presence::Creating, false, &head);
    let review = ReviewId(4);
    assert_eq!(planned.unwrap(), Plan::Reviewing { review });
}
