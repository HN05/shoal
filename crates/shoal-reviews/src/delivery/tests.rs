use super::*;
use crate::reviews::{Author, ReviewTarget, Severity};
use crate::stand_in::finding;
use crate::time::UnixTime;
use shoal_ids::space_ids::SpaceNumber;
use shoal_protocol::threads::ThreadSpace;

fn review(state: ReviewState, findings: u32) -> Review {
    Review {
        id: ReviewId(17),
        number: 1,
        workspace_id: "work".into(),
        workspace: "fix-login".into(),
        workspace_number: Some(SpaceNumber::new(3)),
        target: ReviewTarget::Workspace,
        author: Author::Reviewer {
            space: ThreadSpace::here("reviewer".into()),
            agent: "claude".into(),
        },
        state,
        head: None,
        base: None,
        created_at: UnixTime::from_seconds(1),
        ended_at: None,
        summary: Some("Blocked on one bug.".into()),
        verdict: None,
        threads: (1..=findings)
            .map(|item| {
                let severity = match item {
                    1 => Severity::Blocker,
                    _ => Severity::ShouldFix,
                };
                finding(
                    item,
                    "src/a.rs",
                    severity,
                    &"It panics on an empty list.".repeat(20),
                )
            })
            .collect(),
        reopened: Vec::new(),
        posted: None,
        influences: Vec::new(),
        outdated: None,
        part: None,
    }
}

#[test]
fn a_finished_review_delivers_its_findings_and_the_automated_note() {
    let message = agent_message(&review(ReviewState::Finished, 2));
    assert!(message.contains("1 blocker, 1 should-fix"), "{message}");
    assert!(message.contains("Blocked on one bug."), "{message}");
    assert!(
        message.contains("s1/t1 blocker at src/a.rs:7: Problem 1"),
        "{message}"
    );
    assert!(message.ends_with(AUTOMATED_NOTE));
    let clean = agent_message(&review(ReviewState::Finished, 0));
    assert!(clean.contains("Blocked on one bug."), "{clean}");
    assert!(!clean.ends_with(AUTOMATED_NOTE), "{clean}");
}

#[test]
fn a_long_review_fits_one_agent_message() {
    let message = agent_message(&review(ReviewState::Finished, 40));
    assert!(message.len() <= MAX_AGENT_MESSAGE_LEN, "{}", message.len());
    assert!(!message.contains("1.40 "), "{message}");
    assert!(message.ends_with(AUTOMATED_NOTE));
}

#[test]
fn a_fix_still_present_is_delivered_with_why() {
    let mut review = review(ReviewState::Finished, 0);
    let mut reopened = finding(3, "src/b.rs", Severity::Nit, "It breaks.");
    let mut post = reopened.posts[0].clone();
    post.post.text = "The empty case still panics.".into();
    reopened.posts.push(post);
    review.reopened.push(reopened);
    let message = agent_message(&review);
    assert!(message.contains("no new findings"), "{message}");
    assert!(
        message.contains("s1/t3 nit at src/b.rs:7: Problem 3 (reopened"),
        "{message}"
    );
    assert!(
        message.contains("The empty case still panics."),
        "{message}"
    );
}

#[test]
fn a_cancelled_review_says_so() {
    let cancelled = agent_message(&review(ReviewState::Cancelled, 0));
    assert!(cancelled.contains("cancelled"), "{cancelled}");
}

/// Review `id` of the commit `commit`, the `position`th of a series of
/// two whose first review is 17, in `state` with `findings`.
fn part(id: i64, commit: &str, position: u32, (state, findings): (ReviewState, u32)) -> Review {
    Review {
        id: ReviewId(id),
        number: u32::try_from(id - 15).unwrap(),
        head: Some(commit.into()),
        summary: Some(format!("Summary {position}.")),
        part: Some(crate::reviews::CommitPart {
            series: "s1s1s1s".into(),
            base: "b0b1b2b".into(),
            lead: ReviewId(17),
            position,
            count: 2,
            subject: format!("Commit {position}"),
            patch_id: commit.to_owned(),
        }),
        ..review(state, findings)
    }
}

#[test]
fn a_series_is_delivered_once_its_last_commit_s_review_ended() {
    let first = part(17, "c1c1c1c", 1, (ReviewState::Finished, 1));
    let pending = [
        first.clone(),
        part(18, "c2c2c2c", 2, (ReviewState::Pending, 0)),
    ];
    assert!(Ended::of(&first, &pending).is_none());
    let done = [
        first.clone(),
        part(18, "c2c2c2c", 2, (ReviewState::Finished, 0)),
    ];
    let ended = Ended::of(&first, &done).expect("a series whose every review ended is delivered");
    let message = ended.agent_message();
    for expected in [
        "Reviews s3/review2 to s3/review3",
        "1 blocker",
        "s3/review2, c1c1c1c Commit 1: Summary 1.",
        "s3/review3, c2c2c2c Commit 2: Summary 2.",
        "s1/t1 blocker at src/a.rs:7: Problem 1 (commit c1c1c1c)",
        "git commit --fixup",
    ] {
        assert!(message.contains(expected), "{expected}: {message}");
    }
    assert!(message.ends_with(AUTOMATED_NOTE), "{message}");
    let notice = ended.notice();
    assert!(
        notice.contains("reviews s3/review2 to s3/review3"),
        "{notice}"
    );
    assert!(notice.contains("1 blocker"), "{notice}");
}

#[test]
fn a_series_cancelled_partway_delivers_what_its_finished_reviews_found() {
    let finished = part(17, "c1c1c1c", 1, (ReviewState::Finished, 1));
    let cancelled = part(18, "c2c2c2c", 2, (ReviewState::Cancelled, 0));
    let series = [finished.clone(), cancelled.clone()];
    let message = series_message(&series);
    assert!(
        message.contains("s3/review3, c2c2c2c Commit 2: cancelled"),
        "{message}"
    );
    assert!(message.contains("Problem 1"), "{message}");
    let none_finished = [
        part(17, "c1c1c1c", 1, (ReviewState::Cancelled, 0)),
        cancelled,
    ];
    let message = series_message(&none_finished);
    assert!(message.contains("were cancelled"), "{message}");
}

#[test]
fn a_long_series_with_long_summaries_fits_one_agent_message() {
    let series: Vec<Review> = (0..30)
        .map(|position| {
            let mut review = part(17 + position, "c1c1c1c", 1, (ReviewState::Finished, 6));
            review.summary = Some("A long summary that goes on.\n".repeat(140));
            review
        })
        .collect();
    let message = series_message(&series);
    assert!(message.len() <= MAX_AGENT_MESSAGE_LEN, "{}", message.len());
    assert!(message.contains("more are not shown: reviews"), "{message}");
    assert!(message.contains("Problem 1"), "{message}");
    // The findings left out are those of the later reviews.
    assert!(message.contains("to s3/review31 hold them"), "{message}");
    assert!(message.ends_with(AUTOMATED_NOTE), "{message}");
}

#[test]
fn an_agent_that_cancels_the_rest_of_a_series_still_hears_what_was_found() {
    let finished = part(17, "c1c1c1c", 1, (ReviewState::Finished, 1));
    let cancelled = part(18, "c2c2c2c", 2, (ReviewState::Cancelled, 0));
    let series = [finished, cancelled.clone()];
    assert!(Ended::Series(&series).tells(true));
    let none_finished = [
        part(17, "c1c1c1c", 1, (ReviewState::Cancelled, 0)),
        cancelled,
    ];
    assert!(!Ended::Series(&none_finished).tells(true));
    assert!(Ended::Series(&none_finished).tells(false));
    let alone = review(ReviewState::Cancelled, 0);
    assert!(!Ended::Review(&alone).tells(true));
}
