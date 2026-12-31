use anyhow::Result;
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_protocol::reach::Question;
use shoal_protocol::{agent::Agent, space_names::SpaceName, space_names::SpaceSelector};
use shoal_selectors::Selector;

use crate::{
    agents::{Launch, agent_integration},
    client::connection::CommandPaths,
    config::Effective,
    model::{AgentMove, Protection, Space},
    protocol::ConfigTarget,
    terminal::{self, Recorded, Session},
};

/// The space an attach shows.
pub struct Target(Box<Space>);

impl From<Space> for Target {
    fn from(space: Space) -> Self {
        Self(Box::new(space))
    }
}

impl Target {
    /// A space with a worktree, as the daemon inspects it.
    pub async fn inspected(paths: &CommandPaths, workspace: SpaceSelector) -> Result<Self> {
        let inspection = crate::client::workspaces::inspect(workspace)
            .send(paths)
            .await?;
        Ok(Space::from(inspection.workspace).into())
    }

    /// The space `id` among `listed`, else inspected.
    pub async fn among(paths: &CommandPaths, listed: Vec<Space>, id: SpaceId) -> Result<Self> {
        match listed.into_iter().find(|space| space.id == id) {
            Some(space) => Ok(space.into()),
            None => Self::inspected(paths, SpaceSelector::Id(id)).await,
        }
    }

    pub async fn by_id(paths: &CommandPaths, id: SpaceId) -> Result<Self> {
        let listed = crate::client::spaces::list(paths, Question::Control)
            .await?
            .into_parties_without_worktree();
        Self::among(paths, listed, id).await
    }

    pub fn id(&self) -> &SpaceId {
        &self.0.id
    }

    pub fn name(&self) -> &SpaceName {
        &self.0.name
    }

    pub fn number(&self) -> SpaceNumber {
        self.0.number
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
        crate::settings::of(paths, ConfigTarget::space(&self.0)).await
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

    fn agent(&self) -> Option<&Agent> {
        self.0.agent.as_ref()
    }

    pub(super) fn without_sessions(&self, settings: &Effective) -> String {
        let space = format!("space {} {}", Selector::from(self.number()), self.name());
        let has_worktree = self.0.worktree().is_some();
        let Some(agent) = self.agent() else {
            return match has_worktree {
                true => format!(
                    "{space} has no agent; shoal start --in {} starts one",
                    Selector::from(self.number())
                ),
                false => format!("{space} has no agent"),
            };
        };
        if has_worktree {
            return format!("{space}'s agent has no session to attach");
        }
        match agent_integration(settings, agent).launch() {
            Launch::App(app) => format!(
                "{space} runs in {}, which has no session to attach; open it there",
                app.place()
            ),
            Launch::Acp => format!(
                "{space} has no session to attach; its agent runs over ACP, apart from any \
                 terminal"
            ),
            Launch::Terminal => format!(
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
