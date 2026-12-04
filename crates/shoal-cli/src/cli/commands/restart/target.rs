use shoal_ids::{
    repository_ids::RepositoryId,
    space_ids::{SpaceId, SpaceNumber},
};
use shoal_protocol::{
    hub::{Member, directory::Listed},
    space_names::{SpaceName, SpaceSelector},
};

use crate::cli::commands::space_selection::on_machine;
use crate::model::Space;

#[derive(Debug, Clone)]
pub(super) struct Target {
    pub id: SpaceId,
    pub number: SpaceNumber,
    pub name: SpaceName,
    /// The other machine it runs on; none for this machine's.
    pub machine: Option<Member>,
    /// For a space of this machine, which checks the permissions a restart
    /// gives there; another machine checks its own.
    pub repository: Option<RepositoryId>,
    /// Another machine's listing does not say, so any of its spaces may keep a
    /// restart.
    pub may_keep_restart: bool,
}

impl Target {
    pub(super) fn elsewhere(listed: &Listed, machine: Member) -> Self {
        let space = &listed.space;
        Self {
            id: space.id.clone(),
            number: space.number,
            name: space.name.clone(),
            machine: Some(machine),
            repository: None,
            may_keep_restart: true,
        }
    }

    pub(super) fn selector(&self) -> SpaceSelector {
        SpaceSelector::id(&self.id)
    }

    pub(super) fn machine_name(&self) -> Option<String> {
        self.machine.as_ref().map(|machine| machine.name.clone())
    }

    /// Its name, with the other machine it runs on, as reports show it.
    pub(super) fn shown(&self) -> String {
        on_machine(&self.name, self.machine_name().as_deref())
    }
}

impl From<Space> for Target {
    fn from(space: Space) -> Self {
        Self {
            may_keep_restart: space.restart.is_some(),
            repository: space.repository_id().cloned(),
            id: space.id,
            number: space.number,
            name: space.name,
            machine: None,
        }
    }
}
