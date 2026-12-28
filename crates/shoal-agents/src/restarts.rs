//! `shoal restart` requests: which agent of a space restarts, and the record of
//! each restart, which outlives the request and the daemon until the agent
//! runs again.
use anyhow::{Result, anyhow};
use shoal_daemon_base::claims::{Claim, ClaimKind, Wanted};
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};

use crate::Agents;
use crate::agent::Agent;
use crate::config::permissions::PermissionChange;
use crate::control::Requested;
use crate::daemon::Daemon;
use crate::log;
use crate::model::AgentRestart;
use crate::model::RestartOutcome;
use crate::model::RestartWait;
use crate::model::Space;
use answers::restarted;
use record::Recorded;
use shoal_daemon_base::callers::Caller;
use shoal_protocol::space_names::SpaceSelector;
use shoal_store::operations::OperationId;
use waiters::{RecordedAnswer, Waiter, answer_all};

pub mod agent;
pub mod answers;
pub mod decide;
pub mod deferred;
pub mod failures;
pub mod line;
pub mod record;
pub mod steps;
mod waiters;

pub use line::run as run_line;

/// What the daemon keeps in memory of the restarts it took: the requests
/// that wait for them. A space's restart decisions take its
/// [`ClaimKind::RestartDecision`] claim, and carrying out its recorded
/// restart its [`ClaimKind::RestartAction`] one.
pub struct Restarts {
    /// The requests that wait for each restart kept for a space.
    waiters: waiters::Waiters,
    /// The requests that wait for each restart under way.
    pub answers: answers::Answers,
    /// What records the alert of one that fails.
    pub failures: failures::Failures,
    line: line::Line,
}

impl Restarts {
    pub fn new(failures: failures::Failures) -> Self {
        Self {
            waiters: failures.waiters.clone(),
            answers: failures.answers.clone(),
            failures,
            line: line::Line::default(),
        }
    }
}

/// The restart of `agent` that a request began or joined, which answers
/// once the agent runs again, and the requests `waiting` for the one kept
/// before.
struct BegunNow {
    agent: Agent,
    answer: answers::Receiver,
    waiting: Vec<Waiter>,
}

/// The restart kept for a space that a newer request supersedes: its record,
/// the requests that wait for it once kept, which the newer one answers,
/// and those that wait for it once begun, which the newer one adopts.
#[derive(Default)]
struct Superseded {
    earlier: Option<Recorded>,
    waiting: Vec<Waiter>,
    adopted: answers::Adopted,
}

/// What a request's decision leaves it to do.
enum Decision {
    Answered(RestartOutcome),
    /// Wait for the restart that began.
    Restarting(BegunNow),
    /// Wait for the daemon to act on the restart it recorded.
    Recorded(RecordedAnswer),
}

impl Agents {
    /// Restart the agent of `space` as `restart` says, for `caller`, which
    /// must hold what the restart gives the agent. With `wanted`, a space
    /// that runs another agent restarts none.
    pub async fn restart_space(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        space: &SpaceSelector,
        wanted: Option<&Agent>,
        restart: AgentRestart,
    ) -> Result<RestartOutcome> {
        let space = daemon.spaces().space(space).await?;
        if let Some(change) = &restart.change {
            let repository = space.repository_id();
            (daemon
                .permissions()
                .ensure_change_held(caller, &space, change, repository))
            .await?;
        }
        let asked_by = caller.space_id.clone().unless_root();
        match self
            .decide_restart(daemon, &space, wanted, restart, asked_by)
            .await?
        {
            Decision::Answered(outcome) => Ok(outcome),
            Decision::Restarting(begun) => self.restarted_now(begun).await,
            Decision::Recorded(answer) => recorded_outcome(answer).await,
        }
    }

    /// Decide what becomes of `restart` of the agent of `space`, which
    /// `asked_by` asks for and which supersedes the restart recorded for it,
    /// under the space's decision claim. A space where no agent of `wanted`
    /// runs keeps its recorded restart. It may skip the restart, record it until
    /// the agent's turn ends or in the line, begin it now or with the restart
    /// under way, or record it until the agent that restart started runs. A
    /// restart recorded until the turn ends or in the line answers at once,
    /// since a long wait is the daemon's to keep.
    async fn decide_restart(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        space: &Space,
        wanted: Option<&Agent>,
        restart: AgentRestart,
        asked_by: Option<SpaceId>,
    ) -> Result<Decision> {
        let deciding = self.claim_restart_decision(&space.id).await?;
        let found = self.restartable_agent(space, wanted).await?;
        if let Err(absent @ RestartOutcome::Absent { .. }) = found {
            return Ok(Decision::Answered(absent));
        }
        let Superseded {
            earlier,
            waiting,
            adopted,
        } = self.supersede_kept_restart(daemon, &space.id).await?;
        let (agent, execution) = match found {
            Ok(found) => found,
            Err(skipped) => {
                if let RestartOutcome::Skipped { reason, .. } = &skipped {
                    adopted.fail(reason);
                }
                return Ok(answered(waiting, skipped));
            }
        };
        let earlier = self.of_agent(earlier, &execution).await?;
        let recorded = Recorded {
            space_id: space.id.clone(),
            execution: execution.clone(),
            restart: superseding(earlier, restart),
            asked_by,
            begun: false,
        };
        // A restart under way stopped the agent, whose turn is over.
        if !self.restarting(&execution).await {
            if recorded.restart.wait && !self.agent_turn_ended(&space.id).await? {
                let generation = self.record_restart(daemon, &recorded).await?;
                self.restarts.answers.adopt(generation, adopted);
                return Ok(answered(waiting, waits(agent, RestartWait::Turn)));
            }
            if recorded.restart.sequential {
                let generation = self.line_up(daemon, recorded).await?;
                self.restarts.answers.adopt(generation, adopted);
                return Ok(answered(waiting, waits(agent, RestartWait::Line)));
            }
        }
        match self
            .restart_now(daemon, &recorded, &deciding, adopted)
            .await?
        {
            Requested::Answers(answer) => Ok(Decision::Restarting(BegunNow {
                agent,
                answer,
                waiting,
            })),
            Requested::Settled(adopted) => {
                let generation = self.record_restart(daemon, &recorded).await?;
                self.restarts.answers.adopt(generation, adopted);
                Ok(match recorded.restart.wait {
                    true => answered(waiting, waits(agent, RestartWait::Turn)),
                    false => Decision::Recorded((self.restarts.waiters).wait(
                        &space.id,
                        generation,
                        recorded.asked_by,
                        waiting,
                    )),
                })
            }
        }
    }

    /// Drop the restart the daemon keeps for later for the agent of
    /// `space`, answering the requests that wait for it; one under way goes
    /// on. Returns how the agent would have restarted, if anything was kept.
    pub async fn cancel_restart(
        &self,
        daemon: &dyn Daemon,
        space: &SpaceSelector,
    ) -> Result<Option<AgentRestart>> {
        let space = daemon.spaces().space(space).await?;
        let _deciding = self.claim_restart_decision(&space.id).await?;
        let id = space.id.clone();
        let Superseded {
            earlier: cancelled,
            waiting,
            adopted,
        } = self.supersede_kept_restart(daemon, &id).await?;
        adopted.fail("the restart was cancelled");
        let skipped = RestartOutcome::Skipped {
            agent: None,
            reason: "the restart was cancelled".into(),
        };
        answer_all(waiting, &Ok(skipped));
        Ok(cancelled.map(|recorded| recorded.restart))
    }

    /// Claim the decisions on the restart of the space `id`, which a
    /// request or the daemon makes across the agent's stop and the
    /// records it reads.
    pub(crate) async fn claim_restart_decision(&self, id: &SpaceId) -> Result<Claim> {
        let deciding = Wanted::exclusive(ClaimKind::RestartDecision, [id]);
        self.claims.take(deciding).await
    }

    /// `earlier`, if it is a restart of the agent that runs as `execution`;
    /// one of an agent that exited ended with it.
    async fn of_agent(
        &self,
        earlier: Option<Recorded>,
        execution: &ExecutionId,
    ) -> Result<Option<Recorded>> {
        let Some(earlier) = earlier else {
            return Ok(None);
        };
        let same = self.runs_as_recorded(&earlier, execution).await?;
        Ok(same.then_some(earlier))
    }

    /// Whether the agent of the space `id` ended its turn.
    async fn agent_turn_ended(&self, id: &SpaceId) -> Result<bool> {
        self.turn_ended(id, |agent| agent.space_id == *id).await
    }

    /// Record `recorded`, the restart of the agent of its space, and put
    /// it in the line, since it waits for nothing else.
    async fn line_up(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        recorded: Recorded,
    ) -> Result<OperationId> {
        let id = recorded.space_id.clone();
        let restart = AgentRestart {
            wait: false,
            ..recorded.restart
        };
        let generation = (self.record_restart(
            daemon,
            &Recorded {
                restart,
                ..recorded
            },
        ))
        .await?;
        self.restarts.line.join(&id);
        Ok(generation)
    }

    /// Begin `recorded`, the restart of the agent of its space, under the
    /// `deciding` claim, or have the restart under way take it, with
    /// `adopted`. The user's restart is their interaction with the agent.
    async fn restart_now(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        recorded: &Recorded,
        deciding: &Claim,
        adopted: answers::Adopted,
    ) -> Result<Requested> {
        if recorded.asked_by.is_none() {
            self.record_agent_interaction(&recorded.execution).await;
        }
        let claim = (Some(deciding.id()), answers::Waiter::Request, adopted);
        (self.request_restart(daemon, recorded, None, claim)).await
    }

    /// What the restart of `begun` did once it ended or waits for the
    /// stopped agent's processes, answering the requests that waited for
    /// the restart it replaced too. A restart whose stop never reached the
    /// agent answers once the daemon carried it out after all.
    async fn restarted_now(&self, begun: BegunNow) -> Result<RestartOutcome> {
        let outcome = agent::outcome(begun.agent, restarted(begun.answer).await);
        answer_all(begun.waiting, &outcome);
        outcome
    }

    /// Keep `recorded` for later, returning the generation it takes.
    pub(crate) async fn record_restart(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        recorded: &Recorded,
    ) -> Result<OperationId> {
        let recorded = recorded.clone();
        let (generation, follow_ups) = (self.store)
            .write(move |tx| {
                record::require_restartable(&tx.state(), &recorded)?;
                record::keep(tx, &recorded)
            })
            .await?;
        self.follow_up(daemon, follow_ups).await;
        Ok(generation)
    }

    /// Forget the restart kept for the space `id`, if it has one, with the
    /// requests that wait for it, which a newer request answers or adopts.
    /// Requires the space's decision claim.
    async fn supersede_kept_restart(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        id: &SpaceId,
    ) -> Result<Superseded> {
        let space = id.to_owned();
        let (taken, follow_ups) = self.store.write(move |tx| record::take(tx, &space)).await?;
        let Some((recorded, generation)) = taken else {
            self.follow_up(daemon, follow_ups).await;
            return Ok(Superseded::default());
        };
        // Before the follow-ups, which answer whoever still waits for it.
        let adopted = self.restarts.answers.supersede(generation);
        self.follow_up(daemon, follow_ups).await;
        Ok(Superseded {
            earlier: Some(recorded),
            waiting: self.restarts.waiters.take(id, generation),
            adopted,
        })
    }

    /// Forget the restart of `generation` recorded for the space `id`, which
    /// ended, for `failure` if it failed, unless a newer request replaced it.
    async fn forget_ended_restart(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        id: &SpaceId,
        generation: OperationId,
        failure: Option<String>,
    ) {
        let failures = self.restarts.failures.clone();
        let forgotten = (self.store)
            .write(move |tx| record::end_kept(tx, generation, failure.as_deref(), &failures));
        match forgotten.await {
            Ok(follow_ups) => self.follow_up(daemon, follow_ups).await,
            Err(error) => log!("ended restart of {id} not forgotten: {error:#}"),
        }
    }
}

/// Where a recorded restart stands once the daemon acted on it.
enum Ending {
    /// Its stop never reached the agent, so it waits to begin again, and so
    /// do its requests.
    BeginsAgain,
    /// It goes on until the stopped agent's processes exit and the agent
    /// runs again, which its requests hear now.
    GoesOn,
    /// It is over, for this reason if it failed.
    Over(Option<String>),
}

impl Ending {
    fn of(outcome: &Result<RestartOutcome>) -> Self {
        match outcome {
            Ok(RestartOutcome::Waits { .. }) => Self::GoesOn,
            Ok(_) => Self::Over(None),
            Err(error) if error.is::<answers::Undelivered>() => Self::BeginsAgain,
            Err(error) => Self::Over(Some(format!("{error:#}"))),
        }
    }
}

/// What the daemon did with the recorded restart that `answer` waits for.
async fn recorded_outcome(answer: RecordedAnswer) -> Result<RestartOutcome> {
    (answer.await)
        .map_err(|_| anyhow!("the daemon dropped the restart"))?
        .map_err(|reason| anyhow!(reason))
}

/// `restart`, which supersedes `earlier`: when and how come from it, and
/// the permission changes of both merge, its own winning on a key both set.
fn superseding(earlier: Option<Recorded>, restart: AgentRestart) -> AgentRestart {
    let earlier = earlier.and_then(|earlier| earlier.restart.change);
    let change = PermissionChange::then(earlier, restart.change.clone());
    AgentRestart { change, ..restart }
}

/// That the restart of `agent` waits for what `waits` names.
fn waits(agent: Agent, waits: RestartWait) -> RestartOutcome {
    RestartOutcome::Waits { agent, waits }
}

/// Answer `waiting` and the request with `outcome`.
fn answered(waiting: Vec<Waiter>, outcome: RestartOutcome) -> Decision {
    answer_all(waiting, &Ok(outcome.clone()));
    Decision::Answered(outcome)
}

#[cfg(test)]
mod tests;
