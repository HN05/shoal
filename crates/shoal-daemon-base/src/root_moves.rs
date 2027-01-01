use std::path::PathBuf;

use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::Execution;
use shoal_protocol::space_names::SpaceName;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Running {
    Refused,
    StoppedFirst,
}

pub struct OutsideChat {
    pub id: SpaceId,
    pub name: SpaceName,
    pub root_dir: PathBuf,
    pub tmp: Option<PathBuf>,
    pub files: Option<PathBuf>,
    pub sessions: Option<PathBuf>,
    pub running: Vec<Execution>,
}
