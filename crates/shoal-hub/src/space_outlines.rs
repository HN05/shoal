//! An outline of a space, in a form that no change of the protocol's records
//! alters, so it outlives an update.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{
    member_ids::MemberId,
    space_ids::{SpaceId, SpaceNumber},
};
use shoal_protocol::{
    labels::Labels,
    list_status::ListStatus,
    model::{Repository, Space},
    repository::OriginKey,
    space_names::SpaceName,
};
use shoal_refs::BranchName;
use shoal_store::Key;

use crate::reports::summaries::repository_name;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredOutline {
    pub(crate) machine: MemberId,
    pub(crate) space: SpaceOutline,
}

impl StoredOutline {
    pub(crate) fn key(&self) -> Key {
        outline_key(&self.machine, &self.space.id)
    }
}

pub(crate) fn outline_key(machine: &MemberId, space: &SpaceId) -> Key {
    Key::of(&[machine.as_str(), space.as_str()])
}

/// What a list needs of a space whose record this release cannot read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SpaceOutline {
    pub id: SpaceId,
    pub number: SpaceNumber,
    pub name: SpaceName,
    #[serde(default, skip_serializing_if = "Labels::is_empty")]
    pub labels: Labels,
    /// The space above it, which is space 0 for a top-level one.
    pub parent: SpaceId,
    /// None for a space of no repository.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<OutlinedRepository>,
    /// None for a space without a worktree.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<OutlinedWorktree>,
    /// None while a new space could start below it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unready: Option<Unready>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct OutlinedRepository {
    pub name: String,
    /// None for a checkout without an origin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<OriginKey>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct OutlinedWorktree {
    /// None at a commit without a branch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<BranchName>,
}

/// Why no space can start below a space, as [`ListStatus`] names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum Unready {
    Preparing,
    PreparationBlocked,
    Stopping,
    Removing,
    Moving,
    Reconciling,
    Restoring,
    Updating,
    Failed,
}

impl Unready {
    fn of(status: ListStatus) -> Option<Self> {
        Some(match status {
            ListStatus::Preparing => Self::Preparing,
            ListStatus::PreparationBlocked => Self::PreparationBlocked,
            ListStatus::Stopping => Self::Stopping,
            ListStatus::Removing => Self::Removing,
            ListStatus::Moving => Self::Moving,
            ListStatus::Reconciling => Self::Reconciling,
            ListStatus::Restoring => Self::Restoring,
            ListStatus::Updating => Self::Updating,
            ListStatus::Failed => Self::Failed,
            _ => return None,
        })
    }
}

impl SpaceOutline {
    pub(crate) fn of(space: &Space, repository: Option<&Repository>) -> Self {
        Self {
            id: space.id.clone(),
            number: space.number,
            name: space.name.clone(),
            labels: space.labels.clone(),
            parent: (space.parent.as_ref()).map_or_else(SpaceId::root, |parent| parent.id.clone()),
            repository: repository.map(|repository| OutlinedRepository {
                name: repository_name(repository),
                origin: repository.origin_key(),
            }),
            worktree: (space.space_ref().worktree).map(|worktree| OutlinedWorktree {
                branch: worktree.branch,
            }),
            unready: Unready::of(ListStatus::of(space)),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
