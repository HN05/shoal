//! A usage record is the body of its entry of the change log's usage class,
//! and never holds the time or space that the entry's header gives.
use agent_sessions::TokenUsage;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use shoal_ids::{
    agent_session_ids::AgentSessionId, execution_ids::ExecutionId, member_ids::MemberId,
};

shoal_store::stored_record! {
    /// One model response's usage, as the body of its usage entry keeps it.
    pub(crate) UsageRecord(Usage) in log.usage;
    schema = crate::migrations::SCHEMA;
    samples = tests::samples();
}

/// What one model response used, with what made it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Usage {
    /// The machine that read it; none on a machine no hub has paired.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<MemberId>,
    pub execution: ExecutionId,
    pub session: AgentSessionId,
    pub agent: Agent,
    /// The turn of the session it answered: how many prompts its session
    /// held before it, or the call that started its subagent did. None for
    /// a subagent whose call its session never told.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<u32>,
    /// The ID the model's API gave the response, where the tool names it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub response: Option<String>,
    pub tool: Tool,
    /// The model and the service tier, as the tool names them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service_tier: Option<String>,
    /// The space's mode when it was read, kept since modes change.
    pub mode: String,
    /// The origin of the space's repository, kept since spaces go; none
    /// for a chat without one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<Account>,
    pub tokens: Tokens,
}

/// Whether the session's main agent or one of its subagents made a
/// response.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Agent {
    Main,
    /// A subagent, by the ID its tool gives it; none for one whose file no
    /// event of its session tied to a subagent.
    Subagent {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
    },
}

/// The agent tool and its version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Tool {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

/// The account the tool signed in as.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Account {
    pub hash: AccountHash,
    pub login: Login,
}

/// An account as an opaque hash, so a record never holds an email or a
/// key.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct AccountHash(String);

impl AccountHash {
    /// The hash of `account`, the tool's name for the account it signed
    /// in as: the first 16 bytes of its SHA-256, in hex.
    pub fn of(account: &str) -> Self {
        let digest = Sha256::digest(account.as_bytes());
        Self(
            digest[..16]
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect(),
        )
    }
}

/// How the tool signed in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Login {
    Subscription,
    ApiKey,
    Gateway,
}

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
pub(crate) mod tests;
