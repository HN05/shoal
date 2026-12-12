//! Which worktrees each space has access to: read or write, with or
//! without a hold. See `docs/design/spaces.md#worktree-access`.
use shoal_daemon_base::callers::reach::worktrees::SpaceAccess;
use shoal_ids::space_ids::SpaceId;

pub mod records;

/// Whether a worktree that `accessors` have access to goes once `leaving`
/// ends its access: when no other space holds it.
pub fn goes_without(leaving: &SpaceId, accessors: &[SpaceAccess]) -> bool {
    !(accessors.iter()).any(|access| access.hold && access.space != *leaving)
}

#[cfg(test)]
mod tests;
