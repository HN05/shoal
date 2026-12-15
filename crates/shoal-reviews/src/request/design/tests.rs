use super::*;
use crate::reviews::Severity;
use crate::stand_in::finding;

const THIRD: Option<NonZeroU32> = NonZeroU32::new(3);

/// A finished review of commit `head` by a reviewer that raised `threads`.
fn review(head: &str, threads: Vec<Thread>) -> Review {
    let review: Review = serde_json::from_value(serde_json::json!({
        "id": 4, "number": 1, "workspace_id": "work", "workspace": "fix-login",
        "target": {"kind": "workspace"},
        "author": {"by": "reviewer", "space": {"id": "reviewer"}, "agent": "claude"},
        "state": "finished", "created_at": 0, "head": head,
    }))
    .unwrap();
    Review { threads, ..review }
}

fn on(item: u32, path: &str) -> Thread {
    finding(item, path, Severity::ShouldFix, "Again.")
}

/// The question a request of a review of commit `head` asks.
fn ask(earlier: &[Review], head: &str, check_after: Option<NonZeroU32>) -> Option<String> {
    question(earlier, &head.into(), check_after)
}

#[test]
fn a_round_before_the_check_asks_nothing() {
    let earlier = [review("c1", vec![on(1, "src/a.rs")])];
    assert_eq!(ask(&earlier, "c2", THIRD), None);
}

#[test]
fn a_check_turned_off_asks_nothing() {
    let earlier = [
        review("c1", vec![on(1, "src/a.rs")]),
        review("c2", vec![on(2, "src/a.rs")]),
    ];
    assert_eq!(ask(&earlier, "c3", None), None);
}

#[test]
fn earlier_rounds_without_findings_ask_nothing() {
    let earlier = [review("c1", Vec::new()), review("c2", Vec::new())];
    assert_eq!(ask(&earlier, "c3", THIRD), None);
}

#[test]
fn reviewers_of_the_same_commit_share_its_round() {
    let earlier = [
        review("c1", vec![on(1, "src/a.rs")]),
        review("c1", vec![on(2, "src/a.rs")]),
        review("c2", vec![on(3, "src/a.rs")]),
    ];
    assert_eq!(ask(&earlier, "c2", THIRD), None);
    let asked = ask(&earlier, "c3", THIRD).unwrap();
    assert!(asked.contains("round 3 of this work"), "{asked}");
}

#[test]
fn the_check_round_gives_the_round_and_the_files_most_findings_name_first() {
    let earlier = [
        review("c1", vec![on(1, "src/b.rs"), on(2, "src/a.rs")]),
        review("c2", vec![on(3, "src/a.rs")]),
        review("c3", vec![on(4, "src/a.rs")]),
    ];
    let asked = ask(&earlier, "c4", THIRD).unwrap();
    assert!(asked.contains("round 4 of this work"), "{asked}");
    assert!(
        asked.contains("src/a.rs (3 findings), src/b.rs (1 finding)."),
        "{asked}"
    );
}

#[test]
fn a_reopened_finding_counts_again_for_its_file() {
    let reopening = Review {
        reopened: vec![on(1, "src/a.rs")],
        ..review("c2", Vec::new())
    };
    let earlier = [review("c1", vec![on(1, "src/a.rs")]), reopening];
    let asked = ask(&earlier, "c3", THIRD).unwrap();
    assert!(asked.contains("src/a.rs (2 findings)"), "{asked}");
}

#[test]
fn files_past_the_most_it_names_are_counted() {
    let files = (1..=7).map(|item| on(item, &format!("src/{item}.rs")));
    let earlier = [review("c1", files.collect()), review("c2", Vec::new())];
    let asked = ask(&earlier, "c3", THIRD).unwrap();
    assert!(
        asked.contains("src/5.rs (1 finding), 2 more files."),
        "{asked}"
    );
    assert!(!asked.contains("src/6.rs"), "{asked}");
}

#[test]
fn findings_without_code_ask_without_places() {
    let mut loose = on(1, "src/a.rs");
    loose.posts[0].code.clear();
    let earlier = [review("c1", vec![loose]), review("c2", Vec::new())];
    let asked = ask(&earlier, "c3", THIRD).unwrap();
    assert!(!asked.contains("files most"), "{asked}");
    assert!(asked.contains("symptoms of the design"), "{asked}");
}

#[test]
fn the_reviews_of_one_series_commit_by_commit_share_its_round() {
    let part = |commit: &str, series: &str| {
        let mut review = review(commit, vec![on(1, "src/a.rs")]);
        review.part = Some(crate::reviews::CommitPart {
            series: series.into(),
            base: "b0b1b2b".into(),
            lead: crate::reviews::ReviewId(4),
            position: 1,
            count: 3,
            subject: commit.to_owned(),
            patch_id: commit.to_owned(),
        });
        review
    };
    let earlier = [part("a1", "s1"), part("a2", "s1"), part("a3", "s1")];
    assert_eq!(ask(&earlier, "s2", THIRD), None);
}
