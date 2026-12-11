use super::*;

fn turn(model: Option<&str>, cache_hit: bool) -> Turn {
    Turn {
        execution: "e1".into(),
        session: "s1".into(),
        number: 3,
        model: model.map(str::to_owned),
        responses: 2,
        tokens: Tokens {
            uncached: 12,
            cache_read: 45_600,
            cache_write_5m: 1_000,
            cache_write_1h: 2_500,
            output: 987,
            reasoning: 40,
        },
        cache_hit,
        context: 50_000,
    }
}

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

#[test]
fn a_turn_shows_its_model_tokens_and_whether_its_first_request_hit_the_cache() {
    assert_eq!(
        line(&turn(Some("claude-opus-5-5"), true)),
        "claude-opus-5-5: 12 uncached, 45k cache reads, 3.5k cache writes, 987 output, \
         cache hit on first request"
    );
}

#[test]
fn a_turn_without_a_model_shows_its_tokens_alone() {
    let line = line(&turn(None, false));
    assert!(
        line.starts_with("12 uncached") && line.ends_with("cache miss on first request"),
        "{line}"
    );
}
