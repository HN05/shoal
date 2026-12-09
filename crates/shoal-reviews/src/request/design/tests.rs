use super::*;
use crate::reviews::Severity;
use crate::stand_in::finding;

const THIRD: Option<NonZeroU32> = NonZeroU32::new(3);

/// A finished review by a reviewer that raised `threads`.
fn review(threads: Vec<Thread>) -> Review {
    let review: Review = serde_json::from_value(serde_json::json!({
        "id": 4, "workspace_id": "work", "workspace": "fix-login",
        "target": {"kind": "workspace"},
        "author": {"by": "reviewer", "space": {"id": "reviewer"}, "agent": "claude"},
        "state": "finished", "created_at": 0,
    }))
    .unwrap();
    Review { threads, ..review }
}

fn on(item: u32, path: &str) -> Thread {
    finding(item, path, Severity::ShouldFix, "Again.")
}

#[test]
fn a_round_before_the_check_asks_nothing() {
    let earlier = [review(vec![on(1, "src/a.rs")])];
    assert_eq!(question(&earlier, THIRD), None);
}

#[test]
fn a_check_turned_off_asks_nothing() {
    let earlier = [
        review(vec![on(1, "src/a.rs")]),
        review(vec![on(2, "src/a.rs")]),
    ];
    assert_eq!(question(&earlier, None), None);
}

#[test]
fn earlier_rounds_without_findings_ask_nothing() {
    let earlier = [review(Vec::new()), review(Vec::new())];
    assert_eq!(question(&earlier, THIRD), None);
}

#[test]
fn the_check_round_gives_the_round_and_the_files_most_findings_name_first() {
    let earlier = [
        review(vec![on(1, "src/b.rs"), on(2, "src/a.rs")]),
        review(vec![on(3, "src/a.rs")]),
        review(vec![on(4, "src/a.rs")]),
    ];
    let asked = question(&earlier, THIRD).unwrap();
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
        ..review(Vec::new())
    };
    let earlier = [review(vec![on(1, "src/a.rs")]), reopening];
    let asked = question(&earlier, THIRD).unwrap();
    assert!(asked.contains("src/a.rs (2 findings)"), "{asked}");
}

#[test]
fn files_past_the_most_it_names_are_counted() {
    let files = (1..=7).map(|item| on(item, &format!("src/{item}.rs")));
    let earlier = [review(files.collect()), review(Vec::new())];
    let asked = question(&earlier, THIRD).unwrap();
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
    let earlier = [review(vec![loose]), review(Vec::new())];
    let asked = question(&earlier, THIRD).unwrap();
    assert!(!asked.contains("files most"), "{asked}");
    assert!(asked.contains("symptoms of the design"), "{asked}");
}
