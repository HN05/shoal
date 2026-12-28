//! Replacing the wrapper an upgrade left on an earlier release, once its idle
//! agent is due a wake. The daemon refuses the requests such a wrapper needs to
//! wake its agent, while a new wrapper runs the installed release. A sweep
//! finds the wakes, since what an earlier release asks for or reports, and
//! whether it asks again, is its own.
use std::{sync::Arc, time::Duration};

use anyhow::Result;
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
use shoal_protocol::agent_ends::EndCause;

use crate::{
    Agents,
    agent::Agent,
    agents::{self, Launch, PromptWake},
    control::ProtectionExt as _,
    daemon::Daemon,
    log, messages,
    model::{AgentRestart, Protection, Space},
    replacements::Replacement,
    restarts::record::{self, Recorded},
    time::UnixTime,
    turn_state,
    turns::Turn,
};

mod unseen_turns;

use unseen_turns::UnseenTurns;

const SWEEP_INTERVAL: Duration = Duration::from_secs(10);

/// Why a wrapper that stays wakes no agent.
const OUTDATED: &str = "its wrapper runs an earlier Shoal release and cannot read them";

pub async fn run(agents: Arc<Agents>, daemon: Arc<dyn Daemon>) {
    let mut unseen = UnseenTurns::default();
    loop {
        tokio::time::sleep(SWEEP_INTERVAL).await;
        let _operation = agents.gates.operation().await;
        let sweep = async {
            agents.replace_outdated_wrappers(&*daemon).await;
            (agents.tell_unseen_turns(&*daemon, &mut unseen, UnixTime::now())).await;
        };
        agents.slow_record.pass("outdated wrappers", sweep).await;
    }
}

/// The release an agent's wrapper runs, as its connection shows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum WrapperRelease {
    #[default]
    Current,
    /// Another protocol than the daemon's.
    Outdated,
    /// Outdated, and the daemon asked for a restart. Asking once keeps a
    /// restart that fails from repeating with each sweep.
    Replacing,
}

/// The outdated wrapper of a connected agent, with the agent it runs.
struct Outdated {
    space: SpaceId,
    execution: ExecutionId,
    release: WrapperRelease,
    agent: Agent,
    /// Whether a restart can resume the agent's session.
    resumable: bool,
}

impl Agents {
    /// Records the release of the wrapper of `id`, which reattached or
    /// registered speaking `protocol`.
    pub(crate) async fn note_wrapper_protocol(&self, id: &ExecutionId, protocol: u32) {
        let release = match protocol == crate::protocol::VERSION {
            true => WrapperRelease::Current,
            false => WrapperRelease::Outdated,
        };
        (self.executions)
            .with_agent(id, |agent| agent.wrapper = release)
            .await;
    }

    /// Whether the wrapper of the space `id` is of an earlier release, which
    /// can make no wake it hears of.
    pub async fn wrapper_outdated(&self, id: &SpaceId) -> bool {
        (self.executions)
            .with_agents(|agents| {
                (agents.values()).any(|agent| {
                    agent.workspace_id == *id && agent.wrapper != WrapperRelease::Current
                })
            })
            .await
    }

    /// Replaces each outdated wrapper whose idle agent is due a wake, or
    /// records that the wake failed. A failure in one space does not skip the
    /// others.
    pub async fn replace_outdated_wrappers(&self, daemon: &dyn Daemon) {
        for outdated in self.outdated_wrappers().await {
            if let Err(error) = self.replace_once_due(daemon, &outdated).await {
                let space = &outdated.space;
                log!("outdated wrapper of space {space} not replaced: {error:#}");
            }
        }
    }

    /// An agent the user may be typing to keeps its terminal until they leave
    /// it or message it.
    async fn replace_once_due(&self, daemon: &dyn Daemon, outdated: &Outdated) -> Result<()> {
        let id = &outdated.space;
        let space = daemon.spaces().space_by_id(id).await?;
        if !self.wake_due(daemon, &space, outdated).await? {
            return Ok(());
        }
        let _deciding = self.claim_restart_decision(id).await?;
        if self.restart_recorded(id)? || self.user_may_type(daemon, id).await? {
            return Ok(());
        }
        if !self.replace(daemon, &space, outdated).await? {
            self.record_failed_wake(id.clone(), OUTDATED).await?;
        }
        Ok(())
    }

    /// Whether the agent of `outdated` is due a wake that its wrapper would
    /// make: one its hook cannot make, or any for an agent without one.
    async fn wake_due(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        outdated: &Outdated,
    ) -> Result<bool> {
        let settings = daemon.settings().space_settings(space).await?;
        let (name, execution) = (&outdated.agent, &outdated.execution);
        let hooked = match agents::agent_integration(&settings, name).launch() {
            Launch::Acp => None,
            Launch::App(_) => return Ok(false),
            Launch::Terminal => match agents::prompt_wake(settings.integration(name)) {
                Some(PromptWake::Always) => None,
                Some(PromptWake::WhenHookCannot) => Some(execution),
                None => return Ok(false),
            },
        };
        daemon.links().wake_due(space, hooked).await
    }

    /// Whether a new wrapper takes over from `outdated`. None does while the
    /// agent has work in flight, which its wrapper's end would stop.
    async fn replace(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        outdated: &Outdated,
    ) -> Result<bool> {
        if outdated.release == WrapperRelease::Replacing {
            return Ok(false);
        }
        let turns = self.agent_turns().await?;
        let Some(turn) = (turns.get(&outdated.execution).copied()).filter(Turn::idle) else {
            return Ok(false);
        };
        let agent = (&outdated.agent, outdated.resumable);
        match self.replacement(daemon, space, agent).await? {
            Replacement::Restart => {
                let restart = self.restart_outdated(daemon, &space.id, &outdated.execution);
                restart.await.map(|()| true)
            }
            Replacement::Relaunch => {
                self.relaunch_outdated(daemon, &space.id, (&outdated.execution, turn))
                    .await
            }
            Replacement::Unavailable => Ok(false),
        }
    }

    async fn restart_outdated(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        execution: &ExecutionId,
    ) -> Result<()> {
        let restart = Recorded {
            space_id: id.clone(),
            execution: execution.clone(),
            // A turn that starts first takes the updates, and ends first.
            restart: AgentRestart {
                wait: true,
                ..AgentRestart::default()
            },
            asked_by: None,
            begun: false,
        };
        self.record_restart(daemon, &restart).await?;
        (self.executions)
            .with_agent(execution, |agent| {
                agent.wrapper = WrapperRelease::Replacing;
            })
            .await;
        Ok(())
    }

    /// Put the agent of `execution`, idle in `turn`, to sleep, which the agent
    /// queue ends for the updates that wait. Whether it stops: a done space's
    /// agent waits for `shoal resume`, and one that started another turn takes
    /// them itself.
    async fn relaunch_outdated(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        (execution, turn): (&ExecutionId, Turn),
    ) -> Result<bool> {
        if (self.records.spaces()).space_done(&self.store.state(), id) {
            return Ok(false);
        }
        let sleep = Protection::idle(EndCause::IdleSleep);
        let stopped = self.protect(daemon, execution, &sleep, Some(turn), None);
        Ok(stopped.await.is_some())
    }

    pub(crate) fn restart_recorded(&self, id: &SpaceId) -> Result<bool> {
        Ok(record::find_generation(&self.store.state(), id)?.is_some())
    }

    /// None that is stopping.
    async fn outdated_wrappers(&self) -> Vec<Outdated> {
        (self.executions)
            .with_agents(|agents| {
                (agents.iter())
                    .filter(|(_, agent)| agent.running())
                    .filter(|(_, agent)| agent.wrapper != WrapperRelease::Current)
                    .map(|(execution, agent)| Outdated {
                        space: agent.workspace_id.clone(),
                        execution: execution.clone(),
                        release: agent.wrapper,
                        agent: agent.tracked().name,
                        resumable: agent.resumable(),
                    })
                    .collect()
            })
            .await
    }

    /// Whether the user may be typing to the idle agent of the space `id`,
    /// with no message of theirs waiting for it.
    pub(crate) async fn user_may_type(&self, daemon: &dyn Daemon, id: &SpaceId) -> Result<bool> {
        let state = self.store.state();
        let Some(idle) = turn_state::get(&state, id) else {
            return Ok(false);
        };
        if messages::user_alert_unread(&state, id) {
            return Ok(false);
        }
        self.waits_for_engaged_user(daemon, id, idle.since, UnixTime::now())
            .await
    }
}

#[cfg(test)]
mod tests;
