pub mod holds;
pub mod restore_here;

use crate::space_names::SpaceSelector;

pub struct WorkerStart {
    pub workspace: SpaceSelector,
    pub launch: crate::protocol::operations::LaunchRequest,
    pub blockers: Vec<crate::progress::Blocker>,
    pub pr: Option<crate::forge::items::reference::ItemInput>,
}
