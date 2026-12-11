use super::*;

#[test]
fn counts_keep_three_digits_with_a_suffix() {
    let shown: Vec<String> = [
        0, 999, 1_000, 1_234, 9_999, 45_600, 999_999, 1_500_000, 12_000_000,
    ]
    .into_iter()
    .map(count)
    .collect();
    assert_eq!(
        shown,
        [
            "0", "999", "1.0k", "1.2k", "9.9k", "45k", "999k", "1.5M", "12M"
        ]
    );
}
