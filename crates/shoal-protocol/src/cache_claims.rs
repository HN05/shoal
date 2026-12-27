//! The exclusive caches that admitted work holds until its processes are gone.
use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::cache_claim_ids::CacheClaimId;

/// Where the holder of a claim finds a cache.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Directory {
    /// The cache's one directory, which no other claim has.
    Held,
    /// An empty directory the claim's work has to itself.
    Temporary,
}

/// What admitted work claimed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Claim {
    pub id: CacheClaimId,
    pub caches: BTreeMap<String, Directory>,
}
