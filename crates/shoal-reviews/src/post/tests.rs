use super::*;
use crate::reviews::{Author, ReviewId, ReviewState};
use crate::time::UnixTime;

fn finding(item: u32, path: &str, severity: Severity) -> Thread {
    crate::stand_in::finding(item, path, severity, "It breaks.")
}

fn review(threads: Vec<Thread>) -> Review {
    Review {
        id: ReviewId(9),
        number: 1,
        workspace_id: "work".into(),
        workspace: "fix-login".into(),
        workspace_number: None,
        target: ReviewTarget::Pr {
            url: "https://forge.example/team/repo/pulls/4".parse().unwrap(),
            head: "fix-login".into(),
            base: "main".into(),
            post: true,
        },
        author: Author::Reviewer {
            space: shoal_protocol::threads::ThreadSpace::here("reviewer".into()),
            agent: "claude".into(),
        },
        state: ReviewState::Finished,
        head: Some("0123456789abcdef".into()),
        base: Some("base".into()),
        created_at: UnixTime::from_seconds(1),
        ended_at: None,
        summary: Some("One blocker.".into()),
        verdict: Some(crate::reviews::Verdict::RequestChanges),
        threads,
        reopened: Vec::new(),
        posted: None,
        influences: Vec::new(),
        outdated: None,
        part: None,
    }
}

#[test]
fn findings_on_diff_lines_become_line_comments_and_the_rest_go_in_the_body() {
    let review = review(vec![
        finding(1, "src/a.rs", Severity::Blocker),
        finding(2, "README.md", Severity::Nit),
    ]);
    let inline = |thread: &Thread| thread.about().unwrap().original.path == "src/a.rs";
    let posted = new_review(&review, inline, None);
    // A verdict of any kind posts as a comment.
    assert_eq!(posted.verdict, ReviewVerdict::Comment);
    assert_eq!(posted.comments.len(), 1);
    assert_eq!(posted.comments[0].path, "src/a.rs");
    assert_eq!(posted.comments[0].line, 7);
    assert!(
        posted.comments[0].body.contains("Problem 1"),
        "{}",
        posted.comments[0].body
    );
    assert!(posted.body.starts_with("One blocker."), "{}", posted.body);
    assert!(posted.body.contains("README.md:7"), "{}", posted.body);
    assert!(!posted.body.contains("Problem 1"), "{}", posted.body);
    assert!(posted.body.contains("1 blocker, 1 nit"), "{}", posted.body);
    assert!(posted.body.ends_with(&format!("_{AUTOMATED_NOTE}_")));
    assert!(!posted.body.contains("0123456789ab"), "{}", posted.body);
    // A review of the current head is bound to it.
    assert_eq!(posted.commit, Some("0123456789abcdef".into()));
    posted.validate().unwrap();
}

#[test]
fn a_review_of_a_moved_head_puts_every_finding_in_the_body() {
    let review = review(vec![finding(1, "src/a.rs", Severity::Blocker)]);
    let posted = new_review(&review, |_| false, Some(&"0123456789abcdef".into()));
    assert!(posted.comments.is_empty());
    assert_eq!(posted.commit, None);
    assert!(posted.body.contains("src/a.rs:7"), "{}", posted.body);
    assert!(posted.body.contains("0123456789ab"), "{}", posted.body);
}

#[test]
fn a_clean_review_posts_its_summary_without_the_note() {
    let posted = new_review(&review(Vec::new()), |_| true, None);
    assert_eq!(posted.commit, Some("0123456789abcdef".into()));
    assert!(posted.body.starts_with("One blocker."), "{}", posted.body);
    assert!(!posted.body.contains(AUTOMATED_NOTE), "{}", posted.body);
    posted.validate().unwrap();
}

#[test]
fn a_review_of_one_commit_names_it_and_puts_every_finding_in_the_body() {
    let mut review = review(vec![finding(1, "src/a.rs", Severity::Blocker)]);
    review.head = Some("c1c1c1c1c1c1".into());
    review.part = Some(crate::reviews::CommitPart {
        series: "0123456789abcdef".into(),
        base: "b0b1b2b".into(),
        lead: ReviewId(9),
        position: 2,
        count: 3,
        subject: "Read the series".to_owned(),
        patch_id: "9f8e7d".to_owned(),
    });
    let posted = new_review(&review, |_| true, None);
    assert!(posted.comments.is_empty());
    let expected = "Commit c1c1c1c1c1c1 Read the series (2 of 3): One blocker.";
    assert!(posted.body.starts_with(expected), "{}", posted.body);
    assert!(posted.body.contains("src/a.rs:7"), "{}", posted.body);
    // Bound to the head the series ends at, which the PR shows.
    assert_eq!(posted.commit, Some("0123456789abcdef".into()));
}
