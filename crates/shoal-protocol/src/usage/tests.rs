use agent_sessions::TokenUsage;

use super::*;

#[test]
fn tokens_count_the_input_the_cache_held_apart_from_the_rest() {
    let usage = TokenUsage {
        input: 4_500,
        cache_read: 4_000,
        cache_write: 400,
        cache_write_1h: 300,
        output: 50,
        reasoning: 20,
        ..TokenUsage::default()
    };
    let tokens = Tokens::of(&usage);
    assert_eq!(
        tokens,
        Tokens {
            uncached: 100,
            cache_read: 4_000,
            cache_write_5m: 100,
            cache_write_1h: 300,
            output: 50,
            reasoning: 20,
        }
    );
    assert_eq!((tokens.input(), tokens.cache_writes()), (4_500, 400));
}

#[test]
fn tokens_never_count_below_zero_when_a_tool_reports_parts_larger_than_the_whole() {
    let usage = TokenUsage {
        input: 10,
        cache_read: 20,
        cache_write: 5,
        cache_write_1h: 9,
        ..TokenUsage::default()
    };
    let tokens = Tokens::of(&usage);
    assert_eq!(
        (
            tokens.uncached,
            tokens.cache_write_5m,
            tokens.cache_write_1h
        ),
        (0, 0, 5)
    );
}

#[test]
fn tokens_add_each_part_to_its_own() {
    let one = Tokens {
        uncached: 1,
        cache_read: 2,
        cache_write_5m: 3,
        cache_write_1h: 4,
        output: 5,
        reasoning: 6,
    };
    let sum = one.plus(one);
    assert_eq!(
        sum,
        Tokens {
            uncached: 2,
            cache_read: 4,
            cache_write_5m: 6,
            cache_write_1h: 8,
            output: 10,
            reasoning: 12,
        }
    );
}
