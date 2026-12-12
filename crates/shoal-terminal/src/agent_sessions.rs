use serde::Serialize;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;

use crate::{model::Protection, sessions::Origin};

/// What an agent session runs for, by ID; a host that keeps ownership in its
/// sessions labels them with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Owner<'a> {
    Workspace(&'a SpaceId),
    Chat(&'a SpaceId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OwnerKind {
    Workspace,
    Chat,
}

impl<'a> Owner<'a> {
    pub(crate) fn kind(self) -> OwnerKind {
        match self {
            Self::Workspace(_) => OwnerKind::Workspace,
            Self::Chat(_) => OwnerKind::Chat,
        }
    }

    pub fn id(self) -> &'a SpaceId {
        match self {
            Self::Workspace(id) | Self::Chat(id) => id,
        }
    }
}

/// The name of a session the chat `chat` runs in. A chat's name is a label
/// nothing is built from, so the session takes an opaque one, and
/// `shoal attach` finds the chat by the session's label.
pub fn chat_session_name(chat: &SpaceId) -> String {
    let id: String = chat.as_str().chars().take(8).collect();
    format!("chat-{id}")
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Session {
    pub name: String,
    pub agent: Option<crate::agent::Agent>,
    /// Terminals attached to the session; a host that cannot count them
    /// gives one while it shows the session.
    pub clients: u32,
    #[serde(skip)]
    pub execution: Option<ExecutionId>,
    #[serde(skip)]
    pub stopped: Option<Protection>,
    #[serde(skip)]
    pub place: Origin,
}

impl Session {
    pub fn open(name: String, clients: u32, place: &Origin) -> Self {
        Self {
            name,
            agent: None,
            clients,
            execution: None,
            stopped: None,
            place: place.clone(),
        }
    }

    pub fn output(self) -> shoal_protocol::sessions::TerminalSession {
        shoal_protocol::sessions::TerminalSession {
            name: self.name,
            agent: self.agent,
            clients: self.clients,
        }
    }

    pub fn label(&self) -> String {
        let mut label = self.name.clone();
        if let Some(agent) = &self.agent {
            label.push_str(&format!("  {agent}"));
        }
        if self.stopped.is_some() {
            label.push_str("  stopped");
        }
        if self.clients > 0 {
            label.push_str("  attached");
        }
        label
    }
}

#[cfg(test)]
mod tests;
