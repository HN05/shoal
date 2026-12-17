//! Converting a space into the other kind, and handing its work over to
//! another agent tool. See `docs/design/spaces.md`.
use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;

use crate::{config::modes::ModeName, model::Workspace, workspace::creation::ReplacedChat};

mod cancel;
pub mod decide;
pub mod handoff;
pub mod handovers;
pub mod pending;
pub mod record;
pub mod relocation;
pub mod steps;
pub mod to_agent;
pub mod to_chat;
pub mod to_workspace;

pub use handovers::Handovers;
pub use pending::{Carrying, Conversion, Pending};
pub use relocation::{ConversionStop, Relocating};
pub use to_workspace::WorkspaceConversion;

/// Also the mode the workspace's agent starts in and how it carries on.
#[derive(Debug, Clone)]
pub struct Converting {
    pub chat: crate::model::Space,
    pub mode: ModeName,
    pub carrying: Carrying,
}

impl ReplacedChat for Converting {
    fn mode(&self) -> Option<&ModeName> {
        Some(&self.mode)
    }

    /// Takes the chat's ID, number and name, and the mode and permissions the
    /// chat's agent was given.
    fn workspace(&self, record: Workspace) -> Workspace {
        Workspace {
            id: self.chat.id.clone(),
            number: self.chat.number,
            name: self.chat.name.clone(),
            mode: Some(self.mode.clone()),
            narrowing: self.chat.narrowing,
            ..record
        }
    }

    /// Records that the chat's agent restarts in the workspace once its turn
    /// ends.
    fn replace_chat(&self, tx: &Write<'_>) -> Result<()> {
        let switches = self.carrying.taking.is_some();
        let agent = (&self.mode, &self.chat.narrowing);
        let (chat, execution) = record::replace_chat(tx, &self.chat.id, agent, switches)?;
        let pending = Pending::Workspace(pending::ToWorkspace {
            mode: self.mode.clone(),
            chat: Box::new(chat),
            execution,
            preparation: None,
            hook_failure: None,
            held: false,
            carrying: self.carrying.clone(),
            restart: None,
        });
        pending::record(tx, &self.chat.id, &pending).map(drop)
    }
}

/// One whose agent has yet to start in the new place.
pub fn pending(state: &shoal_store::State, id: &SpaceId) -> Result<Option<Pending>> {
    pending::pending(state, id)
}
