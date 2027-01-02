use std::{collections::HashSet, sync::Arc};

use anyhow::Result;
use shoal_daemon_base::claims::{Claim, ClaimKind, Wanted};
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};

use super::Ending;
use super::answers::{self, Adopted, Receiver, restarted};
use super::record::Recorded;
use super::waiters::{Waiter, answer_all};
use crate::Agents;
use crate::agent::Agent;
use crate::control::Requested;
use crate::daemon::Daemon;
use crate::follow_ups::FollowUps;
use crate::log;
use crate::model::RestartOutcome;
use crate::model::RunningAgent;
use shoal_daemon_base::signals::Wake;
use shoal_protocol::space_names::SpaceSelector;
use shoal_store::operations::OperationId;

pub enum Standing {
    Waits,
    Due,
    Gone,
}

type Acting = (OperationId, Begun, Claim);

enum Begun {
    Restarting(Agent, Receiver),
    Ended(Result<RestartOutcome>),
}

impl Agents {
    /// The restarts of the `converting` spaces wait, since their agents may be
    /// replaced now.
    pub async fn restart_finished_turns(
        self: &Arc<Self>,
        daemon: &Arc<dyn Daemon>,
        converting: &HashSet<SpaceId>,
    ) -> Result<()> {
        self.answer_orphaned_waiters().await?;
        let recorded = super::record::all(&self.store.state())?;
        let agents = self.running_agents().await?;
        let free = |recorded: &Recorded| !converting.contains(&recorded.space_id);
        for recorded in recorded.into_iter().filter(free) {
            let id = &recorded.space_id;
            match self.standing(&recorded, &agents).await? {
                Standing::Waits => {}
                Standing::Due if recorded.restart.sequential => self.restarts.line.join(id),
                Standing::Due | Standing::Gone => {
                    let (agents, daemon, id) = (self.clone(), daemon.clone(), id.clone());
                    tokio::spawn(async move { agents.act_on_restart(&*daemon, &id).await });
                }
            }
        }
        Ok(())
    }

    pub async fn standing(&self, recorded: &Recorded, agents: &[RunningAgent]) -> Result<Standing> {
        let id = &recorded.space_id;
        let acting = self
            .claims
            .is_claimed(ClaimKind::RestartAction, id.as_str());
        if acting.await? {
            return Ok(Standing::Waits);
        }
        let theirs: Vec<&RunningAgent> = (agents.iter())
            .filter(|agent| agent.ran_as(&recorded.execution))
            .collect();
        for agent in &theirs {
            if self.restarting(&agent.execution).await {
                return Ok(Standing::Waits);
            }
        }
        if theirs.is_empty() || theirs.iter().any(|agent| agent.stopped.is_some()) {
            return Ok(Standing::Gone);
        }
        // A wrapper reconnecting to a restarted daemon brings its agent
        // back, and a begun restart goes on until the agent runs again.
        if recorded.begun || theirs.iter().all(|agent| agent.agent.is_none()) {
            return Ok(Standing::Waits);
        }
        let ended =
            recorded.restart.now || (self.turn_ended(id, |agent| agent.space_id == *id)).await?;
        Ok(if ended {
            Standing::Due
        } else {
            Standing::Waits
        })
    }

    /// The restart stays recorded until it ends, so a daemon that exits
    /// meanwhile leaves it to the next. One that waits for the stopped agent's
    /// processes goes on, begun, until the agent runs again. Returns whether
    /// the agent runs again.
    pub async fn act_on_restart(&self, daemon: &dyn Daemon, id: &SpaceId) -> bool {
        let (generation, begun, acting) = match self.begin_recorded_restart(daemon, id).await {
            Ok(Some(begun)) => begun,
            Ok(None) => return false,
            Err(error) => {
                log!("recorded restart of {id} not begun: {error:#}");
                return false;
            }
        };
        let outcome = match begun {
            Begun::Restarting(agent, answer) => {
                super::agent::outcome(agent, restarted(answer).await)
            }
            Begun::Ended(outcome) => outcome,
        };
        let ending = Ending::of(&outcome);
        let waiting = (self.end_recorded_restart(daemon, (id, generation), ending, acting)).await;
        answer_all(waiting, &outcome);
        matches!(outcome, Ok(RestartOutcome::Restarted { .. }))
    }

    /// Holds the space's decision claim, so no request decides on the space
    /// meanwhile. A newer request may record after the line took the space. The
    /// restart is recorded as begun, with its action claim, before the agent
    /// stops for it. That claim stays until the restart ends; a daemon that
    /// exits meanwhile leaves the record to the next.
    async fn begin_recorded_restart(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
    ) -> Result<Option<Acting>> {
        let _deciding = self.claim_restart_decision(id).await?;
        let acting = Wanted::exclusive(ClaimKind::RestartAction, [id]);
        let Some(acting) = self.claims.try_take(acting).await? else {
            return Ok(None);
        };
        let found = super::record::find_generation(&self.store.state(), id)?;
        let Some((recorded, generation)) = found else {
            return Ok(None);
        };
        let space = daemon.spaces().space(&SpaceSelector::id(id)).await?;
        let agent = match self
            .restartable_agent(&space, None, recorded.restart.fresh)
            .await?
        {
            Ok((agent, execution)) if !self.runs_as_recorded(&recorded, &execution).await? => {
                let reason = "the agent scheduled for restart is no longer running".to_owned();
                let agent = Some(agent);
                Err(RestartOutcome::Skipped { agent, reason })
            }
            // Its requests found an agent, so they hear its absence as a skip.
            Err(RestartOutcome::Absent { agent, reason }) => {
                Err(RestartOutcome::Skipped { agent, reason })
            }
            agent => agent,
        };
        let begun = match agent {
            Err(skipped) => Begun::Ended(Ok(skipped)),
            Ok(_) if recorded.begun => return Ok(None),
            Ok(_) if !recorded.restart.now && !self.agent_turn_ended(id).await? => {
                return Ok(None);
            }
            Ok((agent, execution)) => {
                let request = Recorded {
                    execution,
                    ..recorded.clone()
                };
                let claim = (
                    Some(acting.id()),
                    answers::Waiter::Action(generation),
                    Adopted::default(),
                );
                let requested = async {
                    self.ensure_starts(daemon, &space, (&agent, &request))
                        .await?;
                    (self.request_restart(daemon, &request, Some(generation), claim)).await
                };
                match requested.await {
                    Ok(Requested::Answers(answer)) => Begun::Restarting(agent, answer),
                    Ok(Requested::Settled(_) | Requested::TurnStarted(_)) => return Ok(None),
                    Err(error) => Begun::Ended(Err(error)),
                }
            }
        };
        Ok(Some((generation, begun, acting)))
    }

    pub async fn runs_as_recorded(
        &self,
        recorded: &Recorded,
        execution: &ExecutionId,
    ) -> Result<bool> {
        let agents = self.running_agents().await?;
        Ok((agents.iter())
            .any(|agent| agent.execution == *execution && agent.ran_as(&recorded.execution)))
    }

    /// The restart went with its space or a lost record. Each space's records
    /// are read again under its decision claim, which a request that records
    /// one holds, and a space whose restart the daemon carries out keeps its
    /// requests for that.
    async fn answer_orphaned_waiters(&self) -> Result<()> {
        for (id, generations) in self.restarts.waiters.waiting() {
            let _deciding = self.claim_restart_decision(&id).await?;
            let acting = self
                .claims
                .is_claimed(ClaimKind::RestartAction, id.as_str());
            if acting.await? {
                continue;
            }
            let recorded = super::record::generations(&self.store.state(), &id)?;
            for generation in generations.difference(&recorded) {
                let skipped = RestartOutcome::Skipped {
                    agent: None,
                    reason: "the restart went with its space".into(),
                };
                answer_all(self.restarts.waiters.take(&id, *generation), &Ok(skipped));
            }
        }
        Ok(())
    }

    /// The requests wait until the restart is forgotten, since a failed one alerts
    /// when none does.
    async fn end_recorded_restart(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        (id, generation): (&SpaceId, OperationId),
        ending: Ending,
        acting: Claim,
    ) -> Vec<Waiter> {
        let mut waiting = Vec::new();
        if !matches!(ending, Ending::BeginsAgain) {
            match self.claim_restart_decision(id).await {
                Ok(_deciding) => {
                    if let Ending::Over(failure) = ending {
                        (self.forget_ended_restart(daemon, id, generation, failure)).await;
                    }
                    waiting = self.restarts.waiters.take(id, generation);
                }
                Err(error) => log!("ended restart of {id} not forgotten: {error:#}"),
            }
        }
        if let Err(error) = acting.release().await {
            log!("restart of {id} still claimed: {error:#}");
        }
        // A newer restart recorded meanwhile waits for the watcher.
        self.follow_up(daemon, FollowUps::wake(Wake::Agents)).await;
        waiting
    }
}
