//! Acting on the restarts the daemon recorded: once a waiting agent's turn
//! ends, in the line for sequential ones, and dropping one whose agent
//! stopped or exited first. A restart that fails with no request left to
//! answer reaches the coordinator that asked for it, or else the user.
use std::sync::Arc;

use anyhow::Result;
use shoal_daemon_base::claims::{Claim, ClaimKind, Wanted};
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};

use super::answers::{self, Adopted, Receiver, restarted};
use super::record::Recorded;
use super::waiters::{Waiter, answer_all};
use crate::Agents;
use crate::agent::Agent;
use crate::control::Requested;
use crate::daemon::Daemon;
use crate::follow_ups::{Call, FollowUps};
use crate::log;
use crate::model::RestartOutcome;
use crate::model::RunningAgent;
use shoal_daemon_base::alerts::AlertKind;
use shoal_daemon_base::signals::Wake;
use shoal_protocol::space_names::SpaceSelector;
use shoal_store::operations::OperationId;

/// Where the agent of a recorded restart stands.
pub enum Standing {
    /// It waits for its turn to end, for its wrapper to come back, or for
    /// a restart under way.
    Waits,
    /// It restarts now.
    Due,
    /// It stopped or exited, which ends the restart.
    Gone,
}

/// The recorded restart of a space that the daemon began carrying out,
/// with its action claim, which ends with it.
type Acting = (Recorded, OperationId, Begun, Claim);

/// What acting on a recorded restart began.
enum Begun {
    /// The agent restarts, answering once it runs again.
    Restarting(Agent, Receiver),
    /// What the daemon did instead.
    Ended(Result<RestartOutcome>),
}

impl Agents {
    /// Act on each recorded restart whose agent can restart now, or that
    /// it ended: one in the line joins it, and any other restarts at once;
    /// and answer the requests whose restart went with its space.
    pub async fn restart_finished_turns(self: &Arc<Self>, daemon: &Arc<dyn Daemon>) -> Result<()> {
        self.answer_orphaned_waiters().await?;
        let recorded = super::record::all(&self.store.state())?;
        let agents = self.running_agents().await?;
        for recorded in recorded {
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

    /// Where the agent of `recorded` stands among `agents`.
    pub async fn standing(&self, recorded: &Recorded, agents: &[RunningAgent]) -> Result<Standing> {
        let id = &recorded.space_id;
        let acting = self
            .claims
            .is_claimed(ClaimKind::RestartAction, id.as_str());
        if acting.await? {
            return Ok(Standing::Waits);
        }
        // The record ends with the agent it is for, which a newer agent of
        // the space does not take over.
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
            !recorded.restart.wait || (self.turn_ended(id, |agent| agent.space_id == *id)).await?;
        Ok(if ended {
            Standing::Due
        } else {
            Standing::Waits
        })
    }

    /// Restart the agent of the space `id` as the restart recorded for it
    /// says, answering the requests that wait for it, or telling who asked
    /// when it fails and none is left to answer. The restart stays recorded
    /// until it ends, so a daemon that exits meanwhile leaves it to the next,
    /// and one that waits for the stopped agent's processes goes on, begun,
    /// until the agent runs again. Whether the agent runs again.
    pub async fn act_on_restart(&self, daemon: &dyn Daemon, id: &SpaceId) -> bool {
        let (recorded, generation, begun, acting) =
            match self.begin_recorded_restart(daemon, id).await {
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
        // The requests stay for the restart, which waits to begin again.
        let answers = !super::undelivered(&outcome);
        let ended = super::ended(&outcome);
        let waiting =
            (self.end_recorded_restart(daemon, id, generation, (answers, ended), acting)).await;
        let ran = matches!(outcome, Ok(RestartOutcome::Restarted { .. }));
        if !answer_all(waiting, &outcome)
            && let Err(error) = &outcome
        {
            self.report_failed_restart(daemon, &recorded, error).await;
        }
        ran
    }

    /// Begin the restart recorded for the space `id`, with the requests that
    /// wait for it, under the space's decision claim so no request decides on
    /// the space meanwhile. Begins none when nothing is recorded, when the
    /// daemon carries it out already or began it, while the turn it waits for
    /// goes on, or while the agent is still to run after the restart under
    /// way. A newer request may record after the line took the space. The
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
        let agent = match self.restartable_agent(&space, None).await? {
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
            Ok(_) if recorded.restart.wait && !self.agent_turn_ended(id).await? => {
                return Ok(None);
            }
            Ok((agent, execution)) => {
                let request = Recorded {
                    execution,
                    ..recorded.clone()
                };
                let claim = (
                    Some(acting.id()),
                    answers::Waiter::Action,
                    Adopted::default(),
                );
                match (self.request_restart(daemon, &request, Some(generation), claim)).await {
                    Ok(Requested::Answers(answer)) => Begun::Restarting(agent, answer),
                    Ok(Requested::Settled(_)) => return Ok(None),
                    Err(error) => Begun::Ended(Err(error)),
                }
            }
        };
        Ok(Some((recorded, generation, begun, acting)))
    }

    /// Whether `execution`, which a restart of the space of `recorded` picks
    /// now, runs the agent `recorded` is for, as it did or since a restart.
    pub async fn runs_as_recorded(
        &self,
        recorded: &Recorded,
        execution: &ExecutionId,
    ) -> Result<bool> {
        let agents = self.running_agents().await?;
        Ok((agents.iter())
            .any(|agent| agent.execution == *execution && agent.ran_as(&recorded.execution)))
    }

    /// Answer the requests that wait for a restart no longer recorded, which
    /// went with its space or a lost record. Each space's records are read
    /// again under its decision claim, which a request that records one
    /// holds, and a space whose restart the daemon carries out keeps its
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

    /// Let the daemon act on the restarts of the space `id` again, releasing
    /// its `acting` claim, after taking the requests that wait for the
    /// restart of `generation` when it `answers` them, and forgetting the
    /// restart when it `ended`, unless a newer request replaced it. Returns
    /// the requests it took.
    async fn end_recorded_restart(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        id: &SpaceId,
        generation: OperationId,
        (answers, ended): (bool, bool),
        acting: Claim,
    ) -> Vec<Waiter> {
        let mut waiting = Vec::new();
        if answers || ended {
            match self.claim_restart_decision(id).await {
                Ok(_deciding) => {
                    if answers {
                        waiting = self.restarts.waiters.take(id, generation);
                    }
                    if ended {
                        self.forget_ended_restart(daemon, id, generation).await;
                    }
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

    /// Tell the coordinator whose process asked for `recorded`, or else the
    /// user, that its agent did not restart, for `error`.
    async fn report_failed_restart(
        &self,
        daemon: &dyn Daemon,
        recorded: &Recorded,
        error: &anyhow::Error,
    ) {
        let id = &recorded.space_id;
        let Ok(space) = daemon.spaces().space(&SpaceSelector::id(id)).await else {
            return;
        };
        let message = format!("The agent of {} did not restart: {error:#}", space.name);
        let told = match &recorded.asked_by {
            Some(asker) => {
                let kind = AlertKind::RecoveryBlocked;
                daemon
                    .alerts()
                    .tell_space(asker, kind, message.clone())
                    .await
            }
            None => false,
        };
        if !told {
            self.follow_up(
                daemon,
                FollowUps::call(Call::AboutSpace(
                    space.name.clone(),
                    id.clone(),
                    AlertKind::RecoveryBlocked,
                    message,
                )),
            )
            .await;
        }
    }
}
