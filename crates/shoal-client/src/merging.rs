use anyhow::Result;

use crate::connection::{Daemon, Prepared, request};
use shoal_protocol::{
    model::{MergeOptions, MergePath, MergePreview, MergedWorktree, WorktreeMerge},
    protocol::MergingMethod,
    space_names::SpaceSelector,
};

/// How `shoal merge` merges the work of `space`: through its one open PR,
/// or a workspace's branch locally.
pub fn merge_path(space: SpaceSelector) -> Prepared<MergePath> {
    Prepared::new(MergingMethod::MergePath { space })
}

pub async fn preview_merge(
    daemon: &impl Daemon,
    workspace: SpaceSelector,
    options: &MergeOptions,
) -> Result<MergePreview> {
    let preview = MergingMethod::PreviewMerge {
        workspace,
        push: options.push,
        method: options.method,
        message: options.message.clone(),
    };
    request(daemon, preview).await
}

/// Merge a worktree's branch and uncommitted files into another worktree.
pub fn merge_worktrees(merge: WorktreeMerge) -> Prepared<Box<MergedWorktree>> {
    Prepared::new(MergingMethod::MergeWorktrees(Box::new(merge)))
}
