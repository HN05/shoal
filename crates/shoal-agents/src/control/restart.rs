use crate::control::ProtectionExt;
use anyhow::{Context, Result, anyhow, ensure};
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;
use std::collections::HashSet;

use super::stops;
use crate::execution::recovery::{Record, RecordExt as _, Stage};
use crate::follow_ups::FollowUps;
use crate::log;
use crate::model::Protection;
use crate::model::RunningAgent;
use crate::restarts::answers::{Adopted, Receiver, Waiter};
use crate::restarts::decide::Event;
use crate::restarts::record::{self, Attempt, Recorded, Taken, UnderWay};
use crate::restarts::steps::RestartState;
use crate::state::AgentState;
use crate::turn_state;
use shoal_daemon_base::claims::ClaimId;
use shoal_store;
use shoal_store::Write;
use shoal_store::operations::OperationId;
use shoal_terminal::sessions::Origin;

pub mod renewal;
use crate::Agents;

pub(crate) type AgentStop = (Protection, SpaceSelector);

impl Agents {
    /// Lists every execution whose wrapper is gone, since it may have run an
    /// agent.
    pub async fn running_agents(&self) -> Result<Vec<RunningAgent>> {
        // Before the records, so an agent tracked meanwhile shows with what
        // its tracking left recorded, such as a stop a reattach forgot.
        let connections = self.executions.connections().await;
        let state = self.store.state();
        let (executions, reported, stops, renewals, restarted) = (
            shoal_store::all_executions(&state)?,
            turn_state::reported_turns(&state),
            stops::all(&state),
            record::renewals(&state)?,
            crate::executions::registrations::restarted_from(&state),
        );
        let renewing: HashSet<&ExecutionId> =
            renewals.iter().map(|renewal| &renewal.execution).collect();
        let restarted_from = |id: &ExecutionId| restarted.get(id).cloned().unwrap_or_default();
        Ok(connections
            .with_agents(|agents| {
                let mut listed: Vec<RunningAgent> = executions
                    .into_iter()
                    .filter(|execution| !renewing.contains(&execution.id))
                    .filter_map(|execution| {
                        let agent = agents.get(&execution.id);
                        let command = agent.is_none() && execution.agent.is_none();
                        if command && connections.is_connected(&execution.id) {
                            return None;
                        }
                        Some(RunningAgent {
                            agent: agent.map(|agent| agent.name.normalized()),
                            restorable: agent.is_some_and(|agent| agent.recover),
                            state: agent.and(reported.get(&execution.id).map(|turn| turn.0)),
                            interrupted: agent.is_some()
                                && reported.get(&execution.id).is_some_and(|turn| turn.1),
                            stopped: agent.and(stops.get(&execution.id).cloned()),
                            restarted_from: restarted_from(&execution.id),
                            execution: execution.id,
                            space_id: execution.space_id,
                            origin: execution.origin,
                        })
                    })
                    .collect();
                listed.extend(renewals.iter().map(|renewal| RunningAgent {
                    execution: renewal.execution.clone(),
                    space_id: renewal.space_id.clone(),
                    agent: Some(renewal.agent.normalized()),
                    restorable: true,
                    state: None,
                    interrupted: false,
                    origin: None,
                    stopped: None,
                    restarted_from: renewal.earlier.clone(),
                }));
                listed
            })
            .await)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub async fn restart_agent(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        execution: &ExecutionId,
        in_place: bool,
        change: Option<crate::config::permissions::PermissionChange>,
    ) -> Result<Option<Origin>> {
        let space_id = (self.executions)
            .with_agent(execution, |agent| agent.workspace_id.clone())
            .await
            .with_context(|| format!("no connected agent runs execution {execution}"))?;
        let recorded = Recorded {
            space_id,
            execution: execution.to_owned(),
            restart: crate::model::AgentRestart {
                now: true,
                in_place,
                change,
                ..Default::default()
            },
            asked_by: None,
            begun: false,
        };
        let request = (None, Waiter::Request, Adopted::default());
        let answer = (self.request_restart(daemon, &recorded, None, request)).await?;
        crate::restarts::answers::restarted(answer.answers()?).await
    }

    /// Records the restart as begun before the agent's wrapper hears of it, so
    /// a wrapper that reattaches to a later daemon continues it.
    pub async fn request_restart(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        recorded: &Recorded,
        generation: Option<OperationId>,
        (claim, waiter, adopted): (Option<ClaimId>, Waiter, Adopted),
    ) -> Result<Requested> {
        let id = &recorded.execution;
        let stopped = self.agent_stop(id).await;
        // Before the restart is recorded, so a wrapper that reconnects after
        // it has another connection, which the stop does not reach. An agent
        // between its wrappers has none, and the restart under way takes the
        // request.
        let connection = (self.executions)
            .with_agent(id, |agent| agent.stop.clone())
            .await;
        let (request, answers) = (recorded.clone(), self.restarts.answers.clone());
        let (taken, follow_ups) = (self.store)
            .write(move |tx| {
                record::require_restartable(&tx.state(), &request)?;
                let waiting = (&answers, waiter, adopted);
                record::request(tx, &request, generation, claim, waiting)
            })
            .await?;
        self.follow_up(daemon, follow_ups).await;
        let (attempt, answer) = match taken {
            Taken::Begun(attempt, answer) => (attempt, answer),
            Taken::Joined(answer) => return Ok(Requested::Answers(answer)),
            Taken::Settled(adopted) => return Ok(Requested::Settled(adopted)),
            Taken::TurnStarted(adopted) => return Ok(Requested::TurnStarted(adopted)),
        };
        let stop = StopFor {
            stopped,
            fresh: recorded.restart.fresh,
        };
        match (self.stop_for_restart(daemon, id, stop, connection.as_ref())).await {
            Ok(Delivery::Sent) => Ok(Requested::Answers(answer)),
            Ok(Delivery::Reconnected) => {
                self.reset_undelivered(daemon, id, attempt).await;
                Ok(Requested::Answers(answer))
            }
            Err(error) => {
                let reason = format!("{error:#}");
                let generation = attempt.generation;
                let failures = self.restarts.failures.clone();
                let ended =
                    (self.store).write(move |tx| record::fail(tx, generation, &reason, &failures));
                match ended.await {
                    Ok(follow_ups) => self.follow_up(daemon, follow_ups).await,
                    Err(error) => log!("restart of execution {id} not ended: {error:#}"),
                }
                Err(error)
            }
        }
    }

    /// Saves the agent's handoff first, so a wrapper that dies stopping the
    /// agent leaves it for `shoal resume`. Only the `connection` the restart
    /// was recorded for receives the stop: a wrapper that reconnected since
    /// reset the restart, or will.
    pub(crate) async fn stop_for_restart(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        id: &ExecutionId,
        StopFor { stopped, fresh }: StopFor,
        connection: Option<&tokio::sync::watch::Sender<bool>>,
    ) -> Result<Delivery> {
        let turn = self.reported_turn(id).await;
        let handoff = match stopped {
            Some(_) => false,
            None => self.save_restart_handoff(daemon, id, fresh, turn).await?,
        };
        let sent = (self.executions)
            .with_agent(id, |agent| {
                if connection.is_none_or(|connection| !agent.stop.same_channel(connection)) {
                    return Ok(Delivery::Reconnected);
                }
                ensure!(
                    agent.recover || fresh,
                    "{} has no command to resume its session; configure its [agents.profiles.<name>] resume_command",
                    agent.name
                );
                agent.ensure_not_stopped(stopped.as_ref())?;
                (agent.stop.send(true)).map_err(|_| anyhow!("{} disconnected", agent.name))?;
                Ok(Delivery::Sent)
            })
            .await
            .with_context(|| format!("no connected agent runs execution {id}"))
            .flatten();
        if !matches!(sent, Ok(Delivery::Sent)) && handoff {
            self.discard_restart_handoff(daemon, id).await;
        }
        sent
    }

    async fn save_restart_handoff(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        id: &ExecutionId,
        fresh: bool,
        turn: Option<AgentState>,
    ) -> Result<bool> {
        let restartable = (self.executions)
            .with_agent(id, |agent| {
                (agent.recover || fresh).then(|| (agent.workspace_id.clone(), agent.tracked()))
            })
            .await
            .flatten();
        let Some((space, tracked)) = restartable else {
            return Ok(false);
        };
        let id = id.clone();
        let saved = self.write_saved(daemon, move |tx| {
            if crate::saved_agents::rows::of_execution(&tx.state(), &id).is_some() {
                return Ok((false, FollowUps::default()));
            }
            let cause = Protection::restart().cause;
            let record = Record {
                turn,
                ..Record::new(&tracked, Some(&cause), Stage::Stopping, None)
            };
            let key = (&space, &id);
            let at = shoal_protocol::time::UnixTime::now();
            let follow_ups = crate::saved_agents::rows::save_agent(tx, key, record, None, at)?;
            Ok((true, follow_ups))
        });
        saved.await.context("save the agent's recovery record")
    }

    async fn discard_restart_handoff(&self, daemon: &dyn crate::daemon::Daemon, id: &ExecutionId) {
        let id = id.clone();
        let discarded = (self.write_saved(daemon, move |tx| {
            crate::saved_agents::rows::discard_undelivered(tx, &id)
        }))
        .await;
        if let Err(error) = discarded {
            log!("the handoff of a restart that did not begin stays: {error:#}");
        }
    }

    async fn agent_stop(&self, id: &ExecutionId) -> Option<AgentStop> {
        let protection = self.agent_overload(id).await?;
        let space = (self.executions)
            .with_agent(id, |agent| agent.workspace_id.clone())
            .await?;
        Some((protection, self.shown_space(&space)))
    }

    pub async fn restart_under_way(&self, id: &ExecutionId) -> Option<UnderWay> {
        let read = record::under_way(&self.store.state(), id);
        read.unwrap_or_else(|error| {
            log!("restart of execution {id} unreadable: {error:#}");
            None
        })
    }

    async fn restart_at(&self, id: &ExecutionId, states: &[RestartState]) -> bool {
        (self.restart_under_way(id).await)
            .is_some_and(|under_way| states.contains(&under_way.state))
    }

    /// After the resume, a record left behind belongs to the wrapper that
    /// restores it.
    pub async fn restart_requested(&self, id: &ExecutionId) -> bool {
        (self.restart_at(id, &[RestartState::Begun, RestartState::Settled])).await
    }

    pub async fn continue_reattached_restart(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        id: &ExecutionId,
    ) {
        let space = (self.executions)
            .with_agent(id, |agent| agent.workspace_id.clone())
            .await;
        let Some(space) = space else {
            return;
        };
        let execution = id.to_owned();
        let continued = (self.store)
            .write(move |tx| record::reattached(tx, &space, &execution))
            .await;
        match continued {
            Ok(follow_ups) => self.follow_up(daemon, follow_ups).await,
            Err(error) => log!("restart of reattached execution {id} not recorded: {error:#}"),
        }
    }

    /// A wrapper that reattaches reads the attempt before its connection is
    /// published, so its reset leaves a restart begun, or begun again, on that
    /// connection alone.
    pub async fn restart_attempt(&self, id: &ExecutionId) -> Option<Attempt> {
        let read = record::under_way_attempt(&self.store.state(), id);
        read.unwrap_or_else(|error| {
            log!("restart of execution {id} unreadable: {error:#}");
            None
        })
    }

    /// The previous connection never delivered the stop to the wrapper, which
    /// still runs the agent. Holds the space's decision claim, so no request
    /// decides on the space's restarts meanwhile.
    pub async fn restart_undelivered(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        space: &SpaceId,
        id: &ExecutionId,
        attempt: Option<Attempt>,
    ) {
        let Some(attempt) = attempt else {
            return;
        };
        match self.claim_restart_decision(space).await {
            Ok(_deciding) => self.reset_undelivered(daemon, id, attempt).await,
            Err(error) => log!("undelivered restart of execution {id} not reset: {error:#}"),
        }
    }

    async fn reset_undelivered(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        id: &ExecutionId,
        attempt: Attempt,
    ) {
        let reset = (self.store)
            .write(move |tx| record::undelivered(tx, attempt))
            .await;
        match reset {
            Ok(follow_ups) => self.follow_up(daemon, follow_ups).await,
            Err(error) => log!("undelivered restart of execution {id} not reset: {error:#}"),
        }
    }

    /// A turn that starts now would not outlast such a stop.
    pub async fn agent_stopping(&self, id: &ExecutionId) -> bool {
        if self.restart_requested(id).await {
            return true;
        }
        (self.executions.with_agent(id, |agent| !agent.running()))
            .await
            .unwrap_or(false)
    }

    /// Returns whether the agent starts in its wrapper. A newer request no
    /// longer changes how it starts.
    pub async fn settle_restart(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        id: &ExecutionId,
    ) -> Result<(bool, Option<crate::config::permissions::PermissionChange>)> {
        let execution = id.to_owned();
        let settled = (self.store)
            .write(move |tx| record::settle(tx, &execution))
            .await?;
        let (restart, follow_ups) = settled.context("the restart was cancelled")?;
        self.follow_up(daemon, follow_ups).await;
        Ok((restart.in_place, restart.change))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub async fn restart_change(
        &self,
        id: &ExecutionId,
    ) -> Option<crate::config::permissions::PermissionChange> {
        self.restart_under_way(id).await?.restart.change
    }

    pub async fn restarting(&self, id: &ExecutionId) -> bool {
        self.restart_under_way(id).await.is_some()
    }

    /// Lists the agent under the restart while the execution is still recorded,
    /// so something always shows the agent to a stop.
    pub async fn hand_over_restart(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        id: &ExecutionId,
        change: Option<crate::config::permissions::PermissionChange>,
    ) -> Result<()> {
        self.give_restart_change(daemon, id, change).await?;
        let agent = (self.executions)
            .with_agent(id, |agent| agent.name.clone())
            .await
            .context("the restart was cancelled")?;
        let execution = id.to_owned();
        let follow_ups = (self.store)
            .write(move |tx| {
                let mut earlier = crate::executions::registrations::get(&tx.state(), &execution);
                let earlier = std::mem::take(&mut earlier.restarted_from);
                record::step(tx, &execution, &Event::HandOver(&agent, &earlier))
            })
            .await?;
        self.follow_up(daemon, follow_ups).await;
        ensure!(
            self.restart_continues_elsewhere(id).await,
            "the restart was cancelled"
        );
        Ok(())
    }

    pub async fn give_restart_change(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        id: &ExecutionId,
        change: Option<crate::config::permissions::PermissionChange>,
    ) -> Result<()> {
        let (Some(change), id) = (change, id.clone()) else {
            return Ok(());
        };
        self.release_abandoned_claims().await;
        (self.write_saved(daemon, move |tx| {
            Ok((
                (),
                crate::saved_agents::rows::change_permission(tx, &id, &change)?,
            ))
        }))
        .await
        .context("give the restarted agent its permissions")
    }

    pub async fn restart_continues_elsewhere(&self, id: &ExecutionId) -> bool {
        self.restart_at(id, &[RestartState::Renewing]).await
    }

    /// Once a restart resumed the agent, the wrapper's child is the restarted
    /// agent.
    pub async fn agent_started(&self, daemon: &dyn crate::daemon::Daemon, id: &ExecutionId) {
        if !self.restart_at(id, &[RestartState::Resumed]).await {
            return;
        }
        let place = self.execution_place(id).await;
        (self.restart_step(daemon, id, move |tx, execution| {
            record::step(tx, execution, &Event::Started(place.as_ref()))
        }))
        .await;
    }

    pub async fn execution_place(&self, id: &ExecutionId) -> Option<Origin> {
        let execution = id.to_owned();
        match shoal_store::find_execution(&self.store.state(), &execution) {
            Ok(execution) => execution.and_then(|execution| execution.origin),
            Err(error) => {
                log!("place of execution {id} not read: {error:#}");
                None
            }
        }
    }

    pub async fn fail_restart(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        id: &ExecutionId,
        reason: String,
    ) {
        let failures = self.restarts.failures.clone();
        (self.restart_step(daemon, id, move |tx, execution| {
            record::fail_execution(tx, execution, &reason, &failures)
        }))
        .await;
    }

    /// The processes may last until the user ends them, so the restart's
    /// requests are answered with the issue now, and later ones at once, while
    /// the restart continues.
    pub async fn restart_waits(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        id: &ExecutionId,
        issue: &str,
    ) {
        let issue = issue.to_owned();
        (self.restart_step(daemon, id, move |tx, execution| {
            record::step(tx, execution, &Event::Waits(&issue))
        }))
        .await;
    }

    async fn restart_step(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        id: &ExecutionId,
        step: impl FnOnce(&Write<'_>, &ExecutionId) -> Result<FollowUps> + Send + 'static,
    ) {
        let execution = id.to_owned();
        let stepped = self.store.write(move |tx| step(tx, &execution)).await;
        match stepped {
            Ok(follow_ups) => self.follow_up(daemon, follow_ups).await,
            Err(error) => log!("restart of execution {id} not recorded: {error:#}"),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Delivery {
    Sent,
    Reconnected,
}

/// What a restart finds of its agent, and whether that starts without its
/// session.
#[derive(Default)]
pub(crate) struct StopFor {
    pub(crate) stopped: Option<AgentStop>,
    pub(crate) fresh: bool,
}

pub enum Requested {
    Answers(Receiver),
    /// The agent started a turn first, which the restart waits for.
    TurnStarted(Adopted),
    /// The restart under way settled how it starts the agent already, so
    /// another can begin only once the agent runs again.
    Settled(Adopted),
}

impl Requested {
    #[cfg(any(test, feature = "test-support"))]
    pub fn answers(self) -> Result<Receiver> {
        match self {
            Self::Answers(answer) => Ok(answer),
            Self::TurnStarted(_) => anyhow::bail!("the agent started a turn first"),
            Self::Settled(_) => anyhow::bail!("the restart under way started the agent already"),
        }
    }
}

#[derive(Debug)]
pub struct RestartWaits(pub String);

impl std::fmt::Display for RestartWaits {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for RestartWaits {}

#[cfg(test)]
mod tests;
