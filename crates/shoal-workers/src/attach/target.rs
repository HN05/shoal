use anyhow::Result;
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_protocol::reach::Question;
use shoal_protocol::{
    agent::Agent, space_names::SpaceName, space_names::SpaceSelector, status::Inspection,
};
use shoal_selectors::Selector;

use crate::{
    agents::{Launch, agent_integration},
    client::connection::CommandPaths,
    config::Effective,
    model::{AgentMove, Protection, Space},
    protocol::ConfigTarget,
    terminal::{self, Recorded, Session},
};

pub enum Target {
    Workspace(Box<Inspection>),
    Chat(Box<Space>),
}

impl Target {
    pub async fn inspected(paths: &CommandPaths, workspace: SpaceSelector) -> Result<Self> {
        let inspection = crate::client::workspaces::inspect(workspace)
            .send(paths)
            .await?;
        Ok(Self::Workspace(Box::new(inspection)))
    }

    pub async fn among(paths: &CommandPaths, chats: Vec<Space>, id: SpaceId) -> Result<Self> {
        if let Some(chat) = chats.into_iter().find(|chat| chat.id == id) {
            return Ok(Self::Chat(Box::new(chat)));
        }
        Self::inspected(paths, SpaceSelector::Id(id)).await
    }

    pub async fn by_id(paths: &CommandPaths, id: SpaceId) -> Result<Self> {
        let chats = crate::client::spaces::list(paths, Question::Control)
            .await?
            .into_chats();
        Self::among(paths, chats, id).await
    }

    pub fn id(&self) -> &SpaceId {
        match self {
            Self::Workspace(inspection) => &inspection.workspace.id,
            Self::Chat(chat) => &chat.id,
        }
    }

    pub fn name(&self) -> &SpaceName {
        match self {
            Self::Workspace(inspection) => &inspection.workspace.name,
            Self::Chat(chat) => &chat.name,
        }
    }

    pub fn number(&self) -> SpaceNumber {
        match self {
            Self::Workspace(inspection) => inspection.workspace.number,
            Self::Chat(chat) => chat.number,
        }
    }

    /// Each session where an agent Shoal stopped waits is marked with why.
    pub async fn sessions(&self, paths: &CommandPaths) -> Result<Vec<Session>> {
        let settings = self.settings(paths).await?;
        let space = SpaceSelector::id(self.id());
        let places = crate::client::places::places(paths, space).await?;
        let recorded = Recorded::space(&places.executions, &places.places);
        terminal::sessions(&settings, &recorded).await
    }

    pub(super) async fn agent_move(&self, paths: &CommandPaths) -> Result<AgentMove> {
        let space = SpaceSelector::id(self.id());
        Ok(crate::client::places::places(paths, space)
            .await?
            .agent_move)
    }

    pub(super) async fn settings(&self, paths: &CommandPaths) -> Result<Effective> {
        crate::settings::of(paths, self.config()).await
    }

    /// An attach that names a terminal session attaches to that session, or
    /// fails without it.
    pub(super) async fn shows_conversation(
        &self,
        paths: &CommandPaths,
        session: Option<&str>,
    ) -> Result<bool> {
        if session.is_some() {
            return Ok(false);
        }
        self.served_over_acp(paths).await
    }

    pub async fn served_over_acp(&self, paths: &CommandPaths) -> Result<bool> {
        let Some(agent) = self.agent() else {
            return Ok(false);
        };
        let settings = self.settings(paths).await?;
        Ok(matches!(
            agent_integration(&settings, agent).launch(),
            Launch::Acp
        ))
    }

    fn config(&self) -> ConfigTarget {
        match self {
            Self::Workspace(inspection) => {
                ConfigTarget::Space(SpaceSelector::id(&inspection.workspace.id))
            }
            Self::Chat(chat) => ConfigTarget::chat(chat),
        }
    }

    fn agent(&self) -> Option<&Agent> {
        match self {
            Self::Workspace(inspection) => inspection.workspace.agent.as_ref(),
            Self::Chat(chat) => chat.agent.as_ref(),
        }
    }

    pub(super) fn without_sessions(&self, settings: &Effective) -> String {
        let space = format!("space {} {}", Selector::from(self.number()), self.name());
        let Some(agent) = self.agent() else {
            return match self {
                Self::Workspace(_) => format!(
                    "{space} has no agent; shoal start --in {} starts one",
                    Selector::from(self.number())
                ),
                Self::Chat(_) => format!("{space} has no agent"),
            };
        };
        match (self, agent_integration(settings, agent).launch()) {
            (Self::Workspace(_), _) => format!("{space}'s agent has no session to attach"),
            (Self::Chat(_), Launch::App(app)) => format!(
                "{space} runs in {}, which has no session to attach; open it there",
                app.place()
            ),
            (Self::Chat(_), Launch::Acp) => format!(
                "{space} has no session to attach; its agent runs over ACP, apart from any \
                 terminal"
            ),
            (Self::Chat(_), Launch::Terminal) => format!(
                "{space} has no session to attach; its agent runs in the terminal that started it"
            ),
        }
    }

    pub(super) fn stopped_agent(&self, protection: &Protection) -> String {
        format!(
            "{}'s agent is stopped ({}) and resumes once {}",
            self.name(),
            protection.cause,
            protection.wakes(),
        )
    }
}

#[cfg(test)]
mod tests;
