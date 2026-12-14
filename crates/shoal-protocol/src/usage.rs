//! The tokens model responses used, as usage records keep them and as a
//! turn sums them.
mod account;

pub use account::{Account, AccountHash, Login};
use agent_sessions::TokenUsage;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{agent_session_ids::AgentSessionId, execution_ids::ExecutionId};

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

    /// The cache's writes, of either lifetime.
    pub fn cache_writes(&self) -> u64 {
        self.cache_write_5m.saturating_add(self.cache_write_1h)
    }

    /// The whole input: what the cache did not hold, read and wrote.
    pub fn input(&self) -> u64 {
        (self.uncached)
            .saturating_add(self.cache_read)
            .saturating_add(self.cache_writes())
    }

    /// The tokens of `self` and `other` together.
    pub fn plus(self, other: Self) -> Self {
        Self {
            uncached: self.uncached.saturating_add(other.uncached),
            cache_read: self.cache_read.saturating_add(other.cache_read),
            cache_write_5m: self.cache_write_5m.saturating_add(other.cache_write_5m),
            cache_write_1h: self.cache_write_1h.saturating_add(other.cache_write_1h),
            output: self.output.saturating_add(other.output),
            reasoning: self.reasoning.saturating_add(other.reasoning),
        }
    }
}

/// What one turn of an agent's session used, summed from the usage
/// records of its responses, its subagents' included.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Turn {
    pub execution: ExecutionId,
    pub session: AgentSessionId,
    /// Its place in its session: how many prompts its session held through
    /// its own, so its session's first prompt makes turn 1.
    pub number: u32,
    /// The model of its main agent's first response, as the tool names it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    pub responses: u32,
    pub tokens: Tokens,
    /// Whether its main agent's first request read the prompt cache.
    pub cache_hit: bool,
    /// The context its main agent's last response ended with: that
    /// response's input and output.
    pub context: u64,
}

#[cfg(test)]
mod tests;
