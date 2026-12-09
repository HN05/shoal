use super::PulledBranch;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::repository_ids::RepositoryId;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CheckoutSync {
    pub repository_id: RepositoryId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub synced_at: Option<crate::time::UnixTime>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failing_since: Option<crate::time::UnixTime>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct SyncedRepository {
    pub repository_id: RepositoryId,
    pub remote: Option<String>,
    pub default_branch: PulledBranch,
}
