//! `shoal restart` in the daemon: each step of an agent's restart, which its
//! record keeps. `docs/design/agent-lifecycle.md` says how a restart runs.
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
use crate::resumes::continue_review;
use crate::state::AgentState;
use crate::turn_state;
use shoal_daemon_base::claims::ClaimId;
use shoal_store;
use shoal_store::Write;
use shoal_store::operations::OperationId;
use shoal_terminal::sessions::Origin;

pub mod renewal;
use crate::Agents;

/// The protection stop of an agent, with what a message selects its space
/// by.
type AgentStop = (Protection, SpaceSelector);

impl Agents {
    /// Every connected agent, every execution whose wrapper is gone, which
    /// may have run one, every agent whose wrapper reattaches before this
    /// daemon tracks it again, and every agent a restart starts in a new
    /// wrapper, by the execution it ran as; connected commands are left out.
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
                    // Listed below as the restart left it.
                    .filter(|execution| !renewing.contains(&execution.id))
                    .filter_map(|execution| {
                        let agent = agents.get(&execution.id);
                        // Its record names the agent of a reattaching wrapper.
                        let command = agent.is_none() && execution.agent.is_none();
                        if command && connections.is_connected(&execution.id) {
                            return None;
                        }
                        Some(RunningAgent {
                            // Named as `--agent` and recovery records name it.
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

    /// Restart the agent of `execution`, `in_place` or in a new wrapper,
    /// returning once it runs again, with the place of the wrapper that runs
    /// it when that runs in a terminal host. The agent starts again with
    /// `change` made to the permissions it was given.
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

    /// Restart the agent that runs as the execution of `recorded`, which
    /// `claim` carries out and `waiter` waits for, or have the restart under
    /// way take the request,
    /// unless it settled how it starts the agent already. The restart of
    /// `generation`, which the daemon kept for it, begins, or else a new
    /// record. It is recorded as begun before the agent's wrapper hears of
    /// it, so a wrapper that reattaches to a later daemon continues it; one
    /// that does not begin ends again.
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
        };
        match (self.stop_for_restart(daemon, id, stopped, connection.as_ref())).await {
            Ok(Delivery::Sent) => Ok(Requested::Answers(answer)),
            // The restart waits to begin again, and the request with it.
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

    /// Stop the agent of `id`, which the protection stop `stopped` stopped
    /// if any, for its restart, saving its handoff first, so a wrapper that
    /// dies stopping the agent leaves it for `shoal resume`. Only the
    /// `connection` the restart was recorded for receives the stop: a
    /// wrapper that reconnected since reset the restart, or will.
    pub(crate) async fn stop_for_restart(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        id: &ExecutionId,
        stopped: Option<AgentStop>,
        connection: Option<&tokio::sync::watch::Sender<bool>>,
    ) -> Result<Delivery> {
        let turn = self.reported_turn(id).await;
        let handoff = (self.save_restart_handoff(daemon, id, stopped.as_ref(), turn)).await?;
        let sent = (self.executions)
            .with_agent(id, |agent| {
                if connection.is_none_or(|connection| !agent.stop.same_channel(connection)) {
                    return Ok(Delivery::Reconnected);
                }
                ensure!(
                    agent.recover,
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

    /// Save the record of the agent of `id`, which `stopped` stopped and
    /// last reported `turn`, before a restart stops it, unless it saved one
    /// already or nothing resumes its session. Whether it saved one.
    async fn save_restart_handoff(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        id: &ExecutionId,
        stopped: Option<&AgentStop>,
        turn: Option<AgentState>,
    ) -> Result<bool> {
        let restartable = (self.executions)
            .with_agent(id, |agent| {
                (agent.recover).then(|| (agent.workspace_id.clone(), agent.tracked()))
            })
            .await
            .flatten();
        let Some((space, tracked)) = restartable.filter(|_| stopped.is_none()) else {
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

    /// Discard the record a restart of `id` saved before a stop it never
    /// sent.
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

    /// The protection stop of the agent `id`, if any, with what a refusal
    /// to restart it selects its space by.
    async fn agent_stop(&self, id: &ExecutionId) -> Option<AgentStop> {
        let protection = self.agent_overload(id).await?;
        let space = (self.executions)
            .with_agent(id, |agent| agent.workspace_id.clone())
            .await?;
        Some((protection, self.shown_space(&space)))
    }

    /// The restart under way of the agent that runs as `id`, or ran as it
    /// before a new wrapper took it over. One the store cannot read is
    /// logged, and reads as none.
    pub async fn restart_under_way(&self, id: &ExecutionId) -> Option<UnderWay> {
        let read = record::under_way(&self.store.state(), id);
        read.unwrap_or_else(|error| {
            log!("restart of execution {id} unreadable: {error:#}");
            None
        })
    }

    /// Whether the restart under way of `id` is at one of `states`.
    async fn restart_at(&self, id: &ExecutionId, states: &[RestartState]) -> bool {
        (self.restart_under_way(id).await)
            .is_some_and(|under_way| states.contains(&under_way.state))
    }

    /// Whether a restart stops the agent of `id`, or stopped it and has not
    /// resumed it yet; after the resume, a record left behind belongs to
    /// the wrapper that restores it.
    pub async fn restart_requested(&self, id: &ExecutionId) -> bool {
        (self.restart_at(id, &[RestartState::Begun, RestartState::Settled])).await
    }

    /// Continue the restart of the agent of `id`, whose wrapper reattached
    /// waiting for the restart's restore: as the restart the daemon recorded
    /// and began says, or else in a new wrapper.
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

    /// The attempt of the restart under way of the agent of `id`, which a
    /// wrapper that reattaches reads before its connection is published, so
    /// its reset leaves a restart begun, or begun again, on that connection
    /// alone. One the store cannot read is logged, and reads as none.
    pub async fn restart_attempt(&self, id: &ExecutionId) -> Option<Attempt> {
        let read = record::under_way_attempt(&self.store.state(), id);
        read.unwrap_or_else(|error| {
            log!("restart of execution {id} unreadable: {error:#}");
            None
        })
    }

    /// Let `attempt` of the restart the daemon began for the agent of `id`
    /// in the space `space` begin again, as its wrapper reattached still
    /// running the agent, without the stop the previous connection was
    /// sent. Under the space's decision claim, so no request decides on the
    /// space's restarts meanwhile.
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

    /// [`Self::restart_undelivered`] for a caller that holds the space's
    /// decision claim.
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

    /// Whether something stops the tracked agent of `id`, such as a restart
    /// or `shoal stop`, which a turn that starts now would not outlast.
    pub async fn agent_stopping(&self, id: &ExecutionId) -> bool {
        (self.executions.with_agent(id, |agent| !agent.running()))
            .await
            .unwrap_or(false)
    }

    /// Settle how the restart of `id` starts the agent again, which a newer
    /// request no longer changes, returning whether in its wrapper, and
    /// what it changes in the permissions the agent was given. A reviewer is
    /// told to continue its pending review only now, since the agent that
    /// stopped can no longer read the alert.
    pub async fn settle_restart(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        id: &ExecutionId,
    ) -> Result<(bool, Option<crate::config::permissions::PermissionChange>)> {
        let (execution, records) = (id.to_owned(), self.records.clone());
        let settled = (self.store)
            .write(move |tx| {
                let Some((restart, settled)) = record::settle(tx, &execution)? else {
                    return Ok(None);
                };
                let space = shoal_store::executions::get(&tx.state(), &execution)
                    .map(|row| row.space_id.clone());
                let continued = match space {
                    Some(space) => continue_review(tx, &*records, &space)?,
                    None => FollowUps::default(),
                };
                Ok(Some((restart, settled.and(continued))))
            })
            .await?;
        let (restart, follow_ups) = settled.context("the restart was cancelled")?;
        self.follow_up(daemon, follow_ups).await;
        Ok((restart.in_place, restart.change))
    }

    /// What the restart under way of the agent of `id` changes in the
    /// permissions it was given.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn restart_change(
        &self,
        id: &ExecutionId,
    ) -> Option<crate::config::permissions::PermissionChange> {
        self.restart_under_way(id).await?.restart.change
    }

    /// Whether a restart of the agent of `id` is under way, in its wrapper
    /// or for a new one.
    pub async fn restarting(&self, id: &ExecutionId) -> bool {
        self.restart_under_way(id).await.is_some()
    }

    /// Leave the restart of `id`, whose agent's processes stopped, to a new
    /// wrapper, which starts the agent once this one finished, with
    /// `change`, which the restart makes to the permissions it was given and
    /// its wrapper's record takes now. The restart lists the agent from now
    /// on, while the execution is still recorded, so something always shows
    /// the agent to a stop.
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

    /// Make `change`, which the restart of the agent of `id` makes to the
    /// permissions it was given, in the record it restores from.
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

    /// Whether a new wrapper starts the agent of `id` again for its restart.
    pub async fn restart_continues_elsewhere(&self, id: &ExecutionId) -> bool {
        self.restart_at(id, &[RestartState::Renewing]).await
    }

    /// The wrapper of `id` started its child: once a restart resumed the
    /// agent, that child is the restarted agent, which runs in the
    /// wrapper's place.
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

    /// The place the wrapper of `id` registered in a terminal host; none
    /// when it runs outside one or its record cannot be read, which only
    /// leaves the place out of what reads it, such as a restart's report.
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

    /// The restart of `id` ends without the agent running again.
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

    /// The restart of `id` waits for the stopped agent's processes to exit
    /// because of `issue`, which may last until the user ends them. Its
    /// requests are answered with that now, and later ones at once, while the
    /// restart continues.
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

    /// Record a step of the restart of `id` with `step`; a failure is
    /// logged, and leaves the restart where its record says it stands.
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

/// Whether a restart's stop reached the connection it was recorded for.
#[derive(Debug, PartialEq, Eq)]
pub enum Delivery {
    Sent,
    /// The agent's wrapper reconnected, so the stop was not sent.
    Reconnected,
}

/// What a request for an agent's restart began.
pub enum Requested {
    /// The agent restarts, alone or with the restart under way, answering
    /// once it runs again, which [`restarted`](crate::restarts::answers::restarted)
    /// reads.
    Answers(Receiver),
    /// The restart under way settled how it starts the agent already, which
    /// runs again before another restart can begin, with those the request
    /// adopted, which wait for the restart the caller keeps.
    Settled(Adopted),
}

impl Requested {
    /// What answers once the agent runs again, refusing a restart that has
    /// to wait for the one under way.
    #[cfg(any(test, feature = "test-support"))]
    pub fn answers(self) -> Result<Receiver> {
        match self {
            Self::Answers(answer) => Ok(answer),
            Self::Settled(_) => anyhow::bail!("the restart under way started the agent already"),
        }
    }
}

/// A restart that continues after its request was answered, once the
/// stopped agent's remaining processes exit, which the issue it holds keeps
/// from being proven.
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
