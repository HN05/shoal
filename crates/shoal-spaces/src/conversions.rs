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
pub mod to_directory;
pub mod to_profile;
pub mod to_workspace;

pub use handovers::Handovers;
pub use pending::{Conversion, Pending};
pub use relocation::{ConversionStop, Relocating};
pub use to_workspace::WorkspaceConversion;

#[derive(Debug, Clone)]
pub struct Converting {
    pub chat: crate::model::Space,
    pub mode: ModeName,
}

impl ReplacedChat for Converting {
    fn mode(&self) -> Option<&ModeName> {
        Some(&self.mode)
    }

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

    fn replace_chat(&self, tx: &Write<'_>) -> Result<()> {
        let agent = (&self.mode, &self.chat.narrowing);
        let (chat, execution) = record::replace_chat(tx, &self.chat.id, agent)?;
        let pending = Pending::Workspace(pending::ToWorkspace {
            mode: self.mode.clone(),
            chat: Box::new(chat),
            execution,
            preparation: None,
            hook_failure: None,
            held: false,
            restart: None,
        });
        pending::record(tx, &self.chat.id, &pending).map(drop)
    }
}

pub fn pending(state: &shoal_store::State, id: &SpaceId) -> Result<Option<Pending>> {
    pending::pending(state, id)
}
