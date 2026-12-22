use crate::Spaces;
use crate::daemon::Daemon;
use shoal_ids::{
    agent_session_ids::AgentSessionId, execution_ids::ExecutionId, space_ids::SpaceId,
};

use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{
    agent::{Agent, ModelChoice},
    config::{modes::ModeName, permissions::PermissionsConfig},
    execution::recovery::{HandoffBrief, LastSession},
    sessions::Origin,
    spaces::sessions::Leaving,
    stops::StopRequest,
};
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::transcripts::HandedOverSession;

use super::pending::Restart;

mod brief;
mod copies;

pub use copies::Listed;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Taking {
    pub agent: Agent,
    pub mode: ModeName,
    #[serde(default)]
    pub model: ModelChoice,
    #[serde(default)]
    pub narrowing: PermissionsConfig,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// The session the agent resumes under a profile of its harness, in
    /// place of a handoff to a new session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resumes: Option<AgentSessionId>,
}

impl Spaces {
    /// The recorded conversion keeps any agent from starting there meanwhile.
    pub async fn hand_off(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        leaving: Option<Leaving>,
        taking: Taking,
    ) -> Result<()> {
        let selector = SpaceSelector::id(id);
        let listed = match taking.resumes {
            Some(_) => Vec::new(),
            None => (self.copy_sessions(daemon, &self.space(&selector).await?)).await?,
        };
        let origin = leaving.as_ref().and_then(|leaving| leaving.origin.clone());
        let execution = (self.save_taking(daemon, id, leaving, taking, &listed)).await?;
        let restart = Restart { execution, origin };
        let space = id.to_owned();
        (self.store)
            .write(move |tx| super::pending::handed_over(tx, &space, Some(&restart)))
            .await
    }

    pub(crate) async fn save_taking(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        leaving: Option<Leaving>,
        taking: Taking,
        listed: &[Listed],
    ) -> Result<ExecutionId> {
        let handoff = (self.plan_handoff(daemon, id, leaving, taking, listed)).await?;
        self.carry_out_handoff(daemon, handoff).await
    }

    async fn plan_handoff(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        leaving: Option<Leaving>,
        taking: Taking,
        listed: &[Listed],
    ) -> Result<Handoff> {
        let space = self.space(&SpaceSelector::id(id)).await?;
        let told = brief::told(&space, leaving.as_ref(), &taking.agent, listed);
        let sides = match &leaving {
            Some(leaving) => Some(self.handoff_sides(daemon, &space, leaving, &taking).await?),
            None => None,
        };
        let origin = leaving.as_ref().and_then(|leaving| leaving.origin.clone());
        let execution =
            (leaving.map(|leaving| leaving.execution)).unwrap_or_else(ExecutionId::generate);
        let taking = taking.saved(execution.clone(), origin, told);
        Ok(Handoff {
            space,
            execution,
            taking,
            sides,
        })
    }

    /// Puts `taking` in the leaving agent's place in the transaction that
    /// discards it, so a failure keeps the leaving one.
    async fn carry_out_handoff(
        &self,
        daemon: &dyn Daemon,
        handoff: Handoff,
    ) -> Result<ExecutionId> {
        let Handoff {
            space,
            execution,
            taking,
            sides,
        } = handoff;
        self.retire_leaving(daemon, &space, taking).await?;
        if let Some((from, to)) = sides {
            let space = space.id;
            (self.store)
                .write(move |tx| {
                    crate::store::agent_handoffs::record(tx, &space, &from, &to);
                    Ok(())
                })
                .await?;
        }
        Ok(execution)
    }

    async fn retire_leaving(
        &self,
        daemon: &dyn Daemon,
        space: &crate::model::Space,
        taking: LastSession,
    ) -> Result<()> {
        let request = StopRequest::handoff();
        (daemon
            .stops()
            .stop_space_agent_executions(&space.id, &request))
        .await?;
        daemon.agents().hand_over_agent(space, taking).await
    }

    async fn handoff_sides(
        &self,
        daemon: &dyn Daemon,
        space: &crate::model::Space,
        leaving: &Leaving,
        taking: &Taking,
    ) -> Result<(HandedOverSession, HandedOverSession)> {
        let settings = daemon.settings().space_settings(space).await?;
        let from = HandedOverSession {
            agent: leaving.agent.clone(),
            session: leaving.session.clone(),
            integration: settings.integration(&leaving.agent),
        };
        let to = HandedOverSession {
            agent: taking.agent.clone(),
            session: taking.resumes.clone(),
            integration: settings.integration(&taking.agent),
        };
        Ok((from, to))
    }
}

/// Only [`Spaces::plan_handoff`] builds one, and only
/// [`Spaces::carry_out_handoff`] stops and discards the leaving agent.
struct Handoff {
    space: crate::model::Space,
    execution: ExecutionId,
    taking: LastSession,
    sides: Option<(HandedOverSession, HandedOverSession)>,
}

impl Taking {
    /// The session it starts: the one it resumes, else a new one that a
    /// handoff `told` of the work it takes over.
    fn saved(self, execution: ExecutionId, origin: Option<Origin>, told: String) -> LastSession {
        let handoff = (self.resumes.is_none()).then_some(HandoffBrief {
            told,
            note: self.note,
        });
        LastSession {
            execution,
            agent: self.agent,
            session: self.resumes,
            moved: false,
            copied: None,
            converted: false,
            handoff,
            origin,
            stop: None,
            turn: None,
            model: self.model,
            mode: self.mode,
            narrowing: self.narrowing,
        }
    }
}
