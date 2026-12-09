use std::path::Path;

use super::*;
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
        "id": 4, "workspace_id": "work", "workspace": "fix-login",
        "target": {"kind": "workspace"},
        "author": {"by": "reviewer", "space": {"id": "reviewer"}, "agent": "claude"},
        "state": "finished", "created_at": 0,
    }))
    .unwrap()
}

#[test]
fn a_request_names_the_commit_its_base_and_what_it_reviews() {
    let reviewer = workspace(
        "reviewer",
        "repo",
        "review",
        Path::new("/reviews/fix-login"),
    );
    let told = message(
        ReviewId(7),
        &subject(None),
        &reviewer,
        &[],
        NonZeroU32::new(3),
    );
    for part in [
        "Review 7",
        "/reviews/fix-login",
        "git diff f0e1d2c...a1b2c3d",
        "fix-login",
    ] {
        assert!(told.contains(part), "{part}: {told}");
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
    let told = message(
        ReviewId(8),
        &subject(None),
        &reviewer,
        &[earlier],
        NonZeroU32::new(3),
    );
    // A fixed finding names the files changed for it, for its recheck.
    assert!(
        told.contains("Problem 1 (fixed); changed src/a.rs"),
        "{told}"
    );
    assert!(told.contains("Problem 2 (unresolved)"), "{told}");
    assert!(told.contains("latest post: It panics."), "{told}");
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
    let second = message(
        ReviewId(8),
        &subject(None),
        &reviewer,
        &earlier[..1],
        NonZeroU32::new(3),
    );
    assert!(!second.contains("symptoms of the design"), "{second}");
    let third = message(
        ReviewId(9),
        &subject(None),
        &reviewer,
        &earlier,
        NonZeroU32::new(3),
    );
    for part in [
        "review round 3",
        "src/a.rs (2 findings)",
        "symptoms of the design",
    ] {
        assert!(third.contains(part), "{part}: {third}");
    }
}
