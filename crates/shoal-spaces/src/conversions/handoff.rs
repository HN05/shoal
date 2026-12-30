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
    config::{
        modes::ModeName,
        permissions::{PermissionChange, PermissionsConfig},
    },
    execution::recovery::{HandoffBrief, LastSession},
    spaces::sessions::{Leaving, Untold},
    stops::StopRequest,
};
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::transcripts::HandedOverSession;

use super::pending::Restart;

pub(super) mod brief;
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
    /// What the space held when `narrowing` was worked out from it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub narrowed_from: Option<PermissionsConfig>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// How the agent goes on from its own session, in place of a handoff to
    /// a new one.
    #[serde(default, flatten, skip_serializing_if = "Option::is_none")]
    pub continues: Option<Continues>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Continues {
    /// Under another profile of its harness, which resumes this session.
    Resumes(AgentSessionId),
    /// From a fork of its session, once it leaves this mode.
    Leaves(ModeName),
}

impl Continues {
    fn stop(this: Option<&Self>) -> StopRequest {
        match this {
            Some(Self::Leaves(_)) => StopRequest::conversion(),
            Some(Self::Resumes(_)) | None => StopRequest::handoff(),
        }
    }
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
        let listed = match taking.continues {
            Some(_) => Vec::new(),
            None => (self.copy_sessions(daemon, &self.space(&selector).await?)).await?,
        };
        let origin = leaving.as_ref().and_then(|leaving| leaving.origin.clone());
        let taking = taking.narrowed_as(self.space(&selector).await?.narrowing);
        let (mode, narrowing) = (taking.mode.clone(), taking.narrowing);
        let execution = (self.save_taking(daemon, id, leaving, taking, &listed)).await?;
        let restart = Restart { execution, origin };
        let space = id.to_owned();
        (self.store)
            .write(move |tx| {
                crate::spaces::records::record_mode(tx, &space, &mode, &narrowing)?;
                super::pending::handed_over(tx, &space, Some(&restart))
            })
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
        let stop = Continues::stop(taking.continues.as_ref());
        let told = match &taking.continues {
            Some(Continues::Leaves(left)) => brief::changed_mode(&space.name, left, &taking.mode),
            _ => brief::told(&space, leaving.as_ref(), &taking.agent, listed),
        };
        let records = match (&taking.continues, &leaving) {
            (Some(Continues::Leaves(_)), _) => Some(Records::Mode(taking.mode.clone())),
            (_, Some(leaving)) => {
                let (from, to) = (self.handoff_sides(daemon, &space, leaving, &taking)).await?;
                Some(Records::Handoff { from, to })
            }
            (_, None) => None,
        };
        let execution = (leaving.as_ref())
            .map_or_else(ExecutionId::generate, |leaving| leaving.execution.clone());
        let taking = taking.saved(execution.clone(), leaving, told);
        Ok(Handoff {
            space,
            execution,
            taking,
            stop,
            records,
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
            stop,
            records,
        } = handoff;
        (self.retire_leaving(daemon, &space, &stop, taking)).await?;
        if let Some(records) = records {
            let space = space.id;
            (self.store)
                .write(move |tx| records.write(tx, &space))
                .await?;
        }
        Ok(execution)
    }

    async fn retire_leaving(
        &self,
        daemon: &dyn Daemon,
        space: &crate::model::Space,
        stop: &StopRequest,
        taking: LastSession,
    ) -> Result<()> {
        (daemon.stops())
            .stop_space_agent_executions(&space.id, stop)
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
            session: match &taking.continues {
                Some(Continues::Resumes(session)) => Some(session.clone()),
                _ => None,
            },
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
    stop: StopRequest,
    records: Option<Records>,
}

/// What the space records of an agent that took over.
enum Records {
    /// The session the new one continues, once it reports its own.
    Handoff {
        from: HandedOverSession,
        to: HandedOverSession,
    },
    Mode(ModeName),
}

impl Records {
    fn write(self, tx: &shoal_store::Write<'_>, space: &SpaceId) -> Result<()> {
        match self {
            Self::Handoff { from, to } => {
                crate::store::agent_handoffs::record(tx, space, &from, &to);
                Ok(())
            }
            Self::Mode(mode) => {
                let changed = shoal_protocol::events::SpaceEvent::Converted {
                    handoff: None,
                    mode: Some(mode),
                };
                shoal_store::journal::append(tx, space, changed)
            }
        }
    }
}

impl Taking {
    /// With what changed in the space's permissions since the conversion was
    /// asked for, which are `now`.
    fn narrowed_as(self, now: PermissionsConfig) -> Self {
        let Some(from) = self.narrowed_from else {
            return self;
        };
        let since = PermissionChange::between(&from, &now);
        Self {
            narrowing: since.applied_to(self.narrowing),
            ..self
        }
    }

    /// What the agent is `told` and noted, with what the one that `left` was
    /// not told yet.
    fn brief(&self, left: Option<(&Agent, Untold)>, told: String) -> HandoffBrief {
        let brief = HandoffBrief {
            told,
            note: self.note.clone(),
        };
        let Some((agent, untold)) = left else {
            return brief;
        };
        // This conversion saved it itself, before a crash it goes on after.
        if (agent, &untold.mode) == (&self.agent, &self.mode) {
            return untold.brief;
        }
        let goes_on = matches!(self.continues, Some(Continues::Leaves(_)));
        brief::after(untold.brief, brief, goes_on)
    }

    /// The session it starts: the one it resumes, a fork of the one
    /// `leaving` ran, or a new one. The latter two are `told` why, after
    /// what `leaving` was still to be told.
    fn saved(self, execution: ExecutionId, leaving: Option<Leaving>, told: String) -> LastSession {
        // One a new session was to start with has no session to fork.
        let forks = (leaving.as_ref())
            .and_then(|leaving| leaving.untold.as_ref())
            .is_none_or(|untold| untold.forks);
        let left = leaving.as_ref();
        let untold = left.and_then(|left| Some((&left.agent, left.untold.clone()?)));
        let brief = self.brief(untold, told);
        let (session, origin, ran_with, untold) = match leaving {
            Some(leaving) => (
                leaving.session,
                leaving.origin,
                leaving.model,
                leaving.untold,
            ),
            None => Default::default(),
        };
        let (session, converted, handoff, model) = match self.continues {
            Some(Continues::Resumes(session)) => {
                let changed_mode = untold.filter(|_| forks).map(|untold| untold.brief);
                (
                    Some(session),
                    changed_mode.is_some(),
                    changed_mode,
                    self.model,
                )
            }
            Some(Continues::Leaves(_)) => (session, forks, Some(brief), self.model.or(ran_with)),
            None => (None, false, Some(brief), self.model),
        };
        LastSession {
            execution,
            agent: self.agent,
            session,
            moved: false,
            copied: None,
            converted,
            handoff,
            origin,
            stop: None,
            turn: None,
            model,
            mode: self.mode,
            narrowing: self.narrowing,
        }
    }
}

#[cfg(test)]
mod tests;
