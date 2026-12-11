//! How `status` and `log` show the tokens of a turn.
use shoal_protocol::usage::{Tokens, Turn};

/// The model of `turn` and its tokens, on one line.
pub(crate) fn line(turn: &Turn) -> String {
    let tokens = tokens(&turn.tokens);
    match &turn.model {
        Some(model) => format!("{model}: {tokens}, {}", cache(turn)),
        None => format!("{tokens}, {}", cache(turn)),
    }
}

/// The parts of `tokens` a turn's cost turns on.
pub(crate) fn tokens(tokens: &Tokens) -> String {
    format!(
        "{} uncached, {} cache reads, {} cache writes, {} output",
        count(tokens.uncached),
        count(tokens.cache_read),
        count(tokens.cache_writes()),
        count(tokens.output),
    )
}

/// Whether the first request of `turn` read the prompt cache.
pub(crate) fn cache(turn: &Turn) -> &'static str {
    if turn.cache_hit {
        "cache hit on first request"
    } else {
        "cache miss on first request"
    }
}

/// `count` in at most three significant digits, with a `k` or `M` suffix.
pub(crate) fn count(count: u64) -> String {
    const UNITS: [(u64, &str); 2] = [(1_000_000, "M"), (1_000, "k")];
    for (size, suffix) in UNITS {
        if count >= size {
            let tenths = count / (size / 10);
            return match tenths {
                0..100 => format!("{}.{}{suffix}", tenths / 10, tenths % 10),
                _ => format!("{}{suffix}", count / size),
            };
        }
    }
    count.to_string()
}

#[cfg(test)]
mod tests;
