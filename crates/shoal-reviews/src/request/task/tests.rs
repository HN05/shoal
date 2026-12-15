use std::path::Path;

use super::*;
use crate::reviews::ReviewId;
use shoal_ids::space_ids::SpaceNumber;
use shoal_protocol::test_support::workspace;

fn subject(pull: Option<crate::forge::PullRequest>) -> Subject {
    Subject {
        repository: "repo".into(),
        reviewed: Some(workspace("work", "repo", "fix-login", Path::new("/work"))),
        pull,
        head: "a1b2c3d".into(),
        base: "f0e1d2c".into(),
    }
}

/// A finished review of `work` by the reviewer `reviewer`, without findings.
fn review() -> Review {
    serde_json::from_value(serde_json::json!({
        "id": 4, "number": 1, "workspace_id": "work", "workspace": "fix-login",
        "target": {"kind": "workspace"},
        "author": {"by": "reviewer", "space": {"id": "reviewer"}, "agent": "claude"},
        "state": "finished", "created_at": 0,
    }))
    .unwrap()
}

/// What the reviewer in `reviewer` is told of review `id`, with the
/// `earlier` reviews and the reviews of each commit `parts`.
fn told(number: u32, reviewer: &Workspace, earlier: &[Review], parts: &[Review]) -> String {
    let subject = subject(None);
    let asked = Asked {
        review: crate::reviews::selector(Some(SpaceNumber::new(3)), number),
        subject: &subject,
        reviewer,
        parts,
    };
    message(&asked, earlier, NonZeroU32::new(3))
}

#[test]
fn a_request_names_the_commit_its_base_and_what_it_reviews() {
    let reviewer = workspace(
        "reviewer",
        "repo",
        "review",
        Path::new("/reviews/fix-login"),
    );
    let message = told(7, &reviewer, &[], &[]);
    for part in [
        "s3/review7",
        "/reviews/fix-login",
        "git diff f0e1d2c...a1b2c3d",
        "fix-login",
    ] {
        assert!(message.contains(part), "{part}: {message}");
    }
}

#[test]
fn a_request_lists_the_earlier_findings_with_their_outcomes() {
    let reviewer = workspace(
        "reviewer",
        "repo",
        "review",
        Path::new("/reviews/fix-login"),
    );
    let mut fixed =
        crate::stand_in::finding(1, "src/a.rs", crate::reviews::Severity::Nit, "Rename it.");
    fixed.resolution = Some(shoal_protocol::threads::Resolution {
        outcome: shoal_protocol::threads::Outcome::Fixed,
        by: shoal_protocol::threads::Sender::Space,
        by_space: None,
        resolved_at: crate::time::UnixTime::from_seconds(2),
    });
    let open = crate::stand_in::finding(
        2,
        "src/b.rs",
        crate::reviews::Severity::Blocker,
        "It panics.",
    );
    fixed.edits = vec![
        serde_json::from_value(serde_json::json!({
            "at": 1, "space": {"id": "work"}, "numbers": [[1, 1]],
            "files": [{"path": "src/a.rs", "kind": "text", "added": 1, "removed": 1}],
        }))
        .unwrap(),
    ];
    let earlier = Review {
        threads: vec![fixed, open],
        ..review()
    };
    let message = told(8, &reviewer, &[earlier], &[]);
    // A fixed finding names the files changed for it, for its recheck.
    assert!(
        message.contains("Problem 1 (fixed); changed src/a.rs"),
        "{message}"
    );
    assert!(message.contains("Problem 2 (unresolved)"), "{message}");
    assert!(message.contains("latest post: It panics."), "{message}");
}

#[test]
fn the_third_round_asks_about_the_design_with_the_count_and_the_places() {
    let reviewer = workspace(
        "reviewer",
        "repo",
        "review",
        Path::new("/reviews/fix-login"),
    );
    let finding =
        |item| crate::stand_in::finding(item, "src/a.rs", crate::reviews::Severity::Nit, "Again.");
    let earlier = [
        Review {
            threads: vec![finding(1)],
            head: Some("c1".into()),
            ..review()
        },
        Review {
            threads: vec![finding(2)],
            head: Some("c2".into()),
            ..review()
        },
    ];
    let second = told(8, &reviewer, &earlier[..1], &[]);
    assert!(!second.contains("symptoms of the design"), "{second}");
    let third = told(9, &reviewer, &earlier, &[]);
    for part in [
        "review round 3",
        "src/a.rs (2 findings)",
        "symptoms of the design",
    ] {
        assert!(third.contains(part), "{part}: {third}");
    }
}

/// Review `id` of the commit `commit` of the series that ends at
/// `a1b2c3d`, its `position`.
fn part(id: i64, commit: &str, position: u32) -> Review {
    Review {
        id: ReviewId(id),
        number: u32::try_from(id).unwrap(),
        workspace_number: Some(SpaceNumber::new(3)),
        state: crate::reviews::ReviewState::Pending,
        head: Some(commit.into()),
        part: Some(crate::reviews::CommitPart {
            series: "a1b2c3d".into(),
            base: "b0b1b2b".into(),
            lead: ReviewId(7),
            position,
            count: 2,
            subject: format!("Commit {position}"),
            patch_id: commit.to_owned(),
        }),
        ..review()
    }
}

#[test]
fn a_series_request_lists_each_commit_with_its_review_and_the_whole_series() {
    let reviewer = workspace("reviewer", "repo", "review", Path::new("/reviews/work"));
    let parts = [part(7, "c1c1c1c", 1), part(8, "c2c2c2c", 2)];
    let message = told(7, &reviewer, &[], &parts);
    for expected in [
        "f0e1d2c..a1b2c3d",
        "s3/review7: c1c1c1c Commit 1",
        "s3/review8: c2c2c2c Commit 2",
    ] {
        assert!(message.contains(expected), "{expected}: {message}");
    }
}

#[test]
fn an_earlier_finding_of_one_commit_names_that_commit() {
    let reviewer = workspace("reviewer", "repo", "review", Path::new("/reviews/work"));
    let open = crate::stand_in::finding(2, "src/b.rs", crate::reviews::Severity::Blocker, "Oops.");
    let earlier = Review {
        threads: vec![open],
        state: crate::reviews::ReviewState::Finished,
        ..part(5, "c0c0c0c", 1)
    };
    let message = told(7, &reviewer, &[earlier], &[]);
    assert!(
        message.contains("[on commit c0c0c0c Commit 1] (unresolved)"),
        "{message}"
    );
}

#[test]
fn a_long_series_request_names_the_reviews_it_leaves_out() {
    let reviewer = workspace("reviewer", "repo", "review", Path::new("/reviews/work"));
    let parts: Vec<Review> = (1..=400)
        .map(|position| {
            let mut review = part(6 + i64::from(position), "c1c1c1c", position);
            if let Some(part) = &mut review.part {
                part.subject = "A long subject that says a great deal ".repeat(8);
            }
            review
        })
        .collect();
    let message = told(7, &reviewer, &[], &parts);
    assert!(
        message.len() <= MAX_AGENT_MESSAGE_LEN / 2,
        "{}",
        message.len()
    );
    assert!(message.contains("to s3/review406: the "), "{message}");
}
