use shoal_ids::space_ids::SpaceId;
use shoal_refs::CommitId;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attestable {
    pub workspace: SpaceId,
    pub command: String,
    pub check: String,
    pub commit: CommitId,
}
