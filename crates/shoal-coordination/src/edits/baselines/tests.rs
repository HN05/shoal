use super::*;

#[test]
fn edits_reported_before_the_start_are_left_out() {
    let at = UnixTime::from_seconds;
    let reports = vec![
        ("before.rs".to_owned(), at(9)),
        ("at.rs".to_owned(), at(10)),
        ("after.rs".to_owned(), at(11)),
    ];
    assert_eq!(reported_since(reports, at(10)), ["at.rs", "after.rs"]);
}
