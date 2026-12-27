//! What machines report to the hub of their worktrees, and what the hub
//! answers: numbers it holds once for every machine, and the replicas whose
//! home no longer has the worktree.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::member_ids::MemberId;
use shoal_ids::worktree_ids::{WorktreeId, WorktreeNumber};

use super::Member;

/// Every worktree a machine has, which replaces what the hub had for it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WorktreesReport {
    /// The worktrees whose home it is, by the numbers it gives them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub homes: Vec<ReportedWorktree>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub replicas: Vec<ReportedReplica>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ReportedWorktree {
    pub worktree: WorktreeId,
    pub number: WorktreeNumber,
    /// The URL of its repository's origin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    /// Its removal record holds the number for a restore.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub removed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ReportedReplica {
    pub worktree: WorktreeId,
    pub home: MemberId,
}

/// The hub's answer to a machine about its worktrees.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WorktreeNumbering {
    /// The numbers the machine gives its new worktrees, smallest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spares: Vec<WorktreeNumber>,
    /// The number of each worktree the machine is the home of or has a
    /// replica of.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub numbers: Vec<NumberedWorktree>,
    /// Its replicas whose home has reported without the worktree.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub homeless: Vec<WorktreeId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NumberedWorktree {
    pub worktree: WorktreeId,
    pub number: WorktreeNumber,
}

/// Where the hub lists a worktree's home.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WorktreeHome {
    pub machine: Member,
    pub worktree: WorktreeId,
    pub number: WorktreeNumber,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
}
