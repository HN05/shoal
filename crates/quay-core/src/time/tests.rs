use super::{ago, ago_phrase};
use crate::fixtures::at;

#[test]
fn ago_counts_whole_units_of_the_largest_that_fits() {
    let now = 10_000_000;
    let cases = [
        (now + 5, "now"),
        (now - 59, "now"),
        (now - 60, "1m"),
        (now - 3_599, "59m"),
        (now - 3_600, "1h"),
        (now - 86_400 * 2, "2d"),
        (now - 86_400 * 7, "1w"),
        (now - 86_400 * 30, "1mo"),
        (now - 86_400 * 400, "1y"),
    ];
    for (then, text) in cases {
        assert_eq!(
            ago(at(then), at(now)),
            text,
            "{} seconds before",
            now - then
        );
    }
}

#[test]
fn a_phrase_says_ago_except_just_now() {
    assert_eq!(ago_phrase(at(100), at(100)), "just now");
    assert_eq!(ago_phrase(at(100), at(400)), "5m ago");
}
