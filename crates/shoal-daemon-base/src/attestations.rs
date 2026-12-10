use shoal_ids::space_ids::SpaceId;
use shoal_refs::CommitId;

/// A run of the configured command `command` in `workspace`, which began
/// at the committed `commit` and attests the CI check `check` there once
/// it succeeds with the workspace still at that commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attestable {
    pub workspace: SpaceId,
    pub command: String,
    pub check: String,
    pub commit: CommitId,
}
