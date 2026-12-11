use super::count;

#[test]
fn a_count_shows_three_digits_at_most() {
    let shown: Vec<_> = [0, 950, 18_400, 999_999, 1_240_000]
        .into_iter()
        .map(count)
        .collect();
    assert_eq!(shown, ["0", "950", "18k", "999k", "1.2M"]);
}
