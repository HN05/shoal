//! The tokens model responses used, as usage records keep them.
use agent_sessions::TokenUsage;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The tokens of one response, each counted once: the input splits into
/// what the cache did not hold, what it read and what it wrote for each
/// lifetime.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Tokens {
    pub uncached: u64,
    pub cache_read: u64,
    pub cache_write_5m: u64,
    pub cache_write_1h: u64,
    /// Every output token, reasoning included.
    pub output: u64,
    pub reasoning: u64,
}

impl Tokens {
    /// The tokens `usage` reports, whose input counts the cache's reads and
    /// writes too.
    pub fn of(usage: &TokenUsage) -> Self {
        let cache_write_1h = usage.cache_write_1h.min(usage.cache_write);
        Self {
            uncached: (usage.input)
                .saturating_sub(usage.cache_read)
                .saturating_sub(usage.cache_write),
            cache_read: usage.cache_read,
            cache_write_5m: usage.cache_write - cache_write_1h,
            cache_write_1h,
            output: usage.output,
            reasoning: usage.reasoning,
        }
    }
}

#[cfg(test)]
mod tests;
