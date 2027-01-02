use anyhow::{Result, anyhow, ensure};
use shoal_daemon_base::claims::{Claim, ClaimKind, Wanted};
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};

use crate::Agents;
use crate::agent::Agent;
use crate::config::permissions::PermissionChange;
use crate::control::Requested;
use crate::daemon::Daemon;
use crate::log;
use crate::model::AgentRestart;
use crate::model::RestartAnswer;
use crate::model::RestartOutcome;
use crate::model::RestartWait;
use crate::model::Space;
use answers::restarted;
use record::Recorded;
use shoal_daemon_base::callers::Caller;
use shoal_protocol::space_names::SpaceSelector;
use shoal_store::operations::OperationId;
use steps::RestartState;
use waiters::{RecordedAnswer, Waiter, answer_all};

pub mod agent;
pub mod answers;
pub mod decide;
pub mod deferred;
pub mod failures;
mod launchable;
pub mod line;
pub mod record;
pub mod steps;
mod waiters;

pub use line::run as run_line;

/// A space's restart decisions take its [`ClaimKind::RestartDecision`] claim, and
/// carrying out its recorded restart its [`ClaimKind::RestartAction`] one.
pub struct Restarts {
    waiters: waiters::Waiters,
    pub answers: answers::Answers,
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

struct BegunNow {
    agent: Agent,
    answer: answers::Receiver,
    waiting: Vec<Waiter>,
}

#[derive(Default)]
struct KeptRestart {
    earlier: Option<Recorded>,
    waiting: Vec<Waiter>,
    adopted: answers::Adopted,
}

/// `waiting` waits for the restart once kept, which the newer one answers, and
/// `adopted` for it once begun, which the newer one adopts.
struct Superseded {
    waiting: Vec<Waiter>,
    adopted: answers::Adopted,
}

enum Decision {
    Answered(RestartOutcome),
    Restarting(BegunNow),
    Recorded(RecordedAnswer),
}

impl Agents {
    /// `caller` must hold what the restart gives the agent. With `wanted`, a
    /// space that runs another agent restarts none.
    pub async fn restart_space(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        space: &SpaceSelector,
        wanted: Option<&Agent>,
        restart: AgentRestart,
    ) -> Result<RestartAnswer> {
        ensure!(
            !(restart.fresh && restart.in_place),
            "a fresh restart opens a new terminal; restart without in_place"
        );
        let space = daemon.spaces().space(space).await?;
        if let Some(change) = &restart.change {
            let repository = space.repository_id();
            (daemon
                .permissions()
                .ensure_change_held(caller, &space, change, repository))
            .await?;
        }
        let asked_by = caller.space_id.clone().unless_root();
        let (decision, superseded) = self
            .decide_restart(daemon, &space, wanted, restart, asked_by)
            .await?;
        let outcome = match decision {
            Decision::Answered(outcome) => outcome,
            Decision::Restarting(begun) => self.restarted_now(begun).await?,
            Decision::Recorded(answer) => recorded_outcome(answer).await?,
        };
        Ok(RestartAnswer {
            outcome,
            superseded,
        })
    }

    /// Decides under the space's decision claim, naming the restart it
    /// replaces. One it refuses leaves that as it was. A restart recorded until
    /// the turn ends or in the line answers at once, since a long wait is the
    /// daemon's to keep.
    async fn decide_restart(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        space: &Space,
        wanted: Option<&Agent>,
        restart: AgentRestart,
        asked_by: Option<SpaceId>,
    ) -> Result<(Decision, Option<AgentRestart>)> {
        let deciding = self.claim_restart_decision(&space.id).await?;
        let found = self.restartable_agent(space, wanted, restart.fresh).await?;
        let (agent, execution) = match found {
            Ok(found) => found,
            Err(refused) => return Ok((Decision::Answered(refused), None)),
        };
        let mut recorded = Recorded {
            space_id: space.id.clone(),
            execution,
            restart,
            asked_by,
            begun: false,
        };
        self.ensure_starts(daemon, space, (&agent, &recorded))
            .await?;
        let under_way = self.restart_under_way(&recorded.execution).await;
        if under_way.is_none()
            && let Some(reason) = self.unknown_turn_end(daemon, space, &recorded).await?
        {
            let agent = Some(agent);
            let refused = RestartOutcome::Skipped { agent, reason };
            return Ok((Decision::Answered(refused), None));
        }
        let kept = self.supersede_kept_restart(daemon, &space.id).await?;
        let earlier = self.of_agent(kept.earlier, &recorded.execution).await?;
        let earlier = earlier.map(|earlier| earlier.restart);
        let joined = (under_way.as_ref())
            .filter(|under_way| under_way.state == RestartState::Begun)
            .map(|under_way| under_way.restart.clone());
        let superseded = earlier.clone().or(joined);
        recorded.restart = superseding(earlier, recorded.restart);
        let replaced = Superseded {
            waiting: kept.waiting,
            adopted: kept.adopted,
        };
        // A restart under way stopped the agent, whose turn is over.
        let decided = match under_way {
            None => (self.restart_or_wait(daemon, (agent, recorded), &deciding, replaced)).await,
            Some(_) => (self.restart_at_once(daemon, (agent, recorded), &deciding, replaced)).await,
        };
        Ok((decided?, superseded))
    }

    async fn restart_or_wait(
        &self,
        daemon: &dyn Daemon,
        (agent, recorded): (Agent, Recorded),
        deciding: &Claim,
        replaced: Superseded,
    ) -> Result<Decision> {
        if !recorded.restart.now && !self.agent_turn_ended(&recorded.space_id).await? {
            return (self.keep_restart(daemon, (agent, recorded), RestartWait::Turn, replaced))
                .await;
        }
        if recorded.restart.sequential {
            let id = recorded.space_id.clone();
            let kept =
                (self.keep_restart(daemon, (agent, recorded), RestartWait::Line, replaced)).await?;
            self.restarts.line.join(&id);
            return Ok(kept);
        }
        (self.restart_at_once(daemon, (agent, recorded), deciding, replaced)).await
    }

    async fn restart_at_once(
        &self,
        daemon: &dyn Daemon,
        (agent, recorded): (Agent, Recorded),
        deciding: &Claim,
        Superseded { waiting, adopted }: Superseded,
    ) -> Result<Decision> {
        let requested = self.restart_now(daemon, &recorded, deciding, adopted);
        let adopted = match requested.await? {
            Requested::Answers(answer) => {
                return Ok(Decision::Restarting(BegunNow {
                    agent,
                    answer,
                    waiting,
                }));
            }
            Requested::Settled(adopted) if recorded.restart.now => adopted,
            Requested::Settled(adopted) | Requested::TurnStarted(adopted) => {
                let replaced = Superseded { waiting, adopted };
                let kept = (agent, recorded);
                return (self.keep_restart(daemon, kept, RestartWait::Turn, replaced)).await;
            }
        };
        let generation = self.record_restart(daemon, &recorded).await?;
        self.restarts.answers.adopt(generation, adopted);
        Ok(Decision::Recorded((self.restarts.waiters).wait(
            &recorded.space_id,
            generation,
            recorded.asked_by,
            waiting,
        )))
    }

    async fn keep_restart(
        &self,
        daemon: &dyn Daemon,
        (agent, recorded): (Agent, Recorded),
        wait: RestartWait,
        Superseded { waiting, adopted }: Superseded,
    ) -> Result<Decision> {
        let generation = self.record_restart(daemon, &recorded).await?;
        self.restarts.answers.adopt(generation, adopted);
        Ok(answered(waiting, waits(agent, wait)))
    }

    pub async fn cancel_restart(
        &self,
        daemon: &dyn Daemon,
        space: &SpaceSelector,
    ) -> Result<Option<AgentRestart>> {
        let space = daemon.spaces().space(space).await?;
        let _deciding = self.claim_restart_decision(&space.id).await?;
        let id = space.id.clone();
        let KeptRestart {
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

    pub(crate) async fn claim_restart_decision(&self, id: &SpaceId) -> Result<Claim> {
        let deciding = Wanted::exclusive(ClaimKind::RestartDecision, [id]);
        self.claims.take(deciding).await
    }

    /// A restart of an agent that exited ended with it.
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

    async fn agent_turn_ended(&self, id: &SpaceId) -> Result<bool> {
        self.turn_ended(id, |agent| agent.space_id == *id).await
    }

    /// Requires the space's decision claim, `deciding`. The user's restart is
    /// their interaction with the agent.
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

    /// A restart whose stop never reached the agent answers once the daemon
    /// carried it out after all.
    async fn restarted_now(&self, begun: BegunNow) -> Result<RestartOutcome> {
        let outcome = agent::outcome(begun.agent, restarted(begun.answer).await);
        answer_all(begun.waiting, &outcome);
        outcome
    }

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

    async fn supersede_kept_restart(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        id: &SpaceId,
    ) -> Result<KeptRestart> {
        let space = id.to_owned();
        let (taken, follow_ups) = self.store.write(move |tx| record::take(tx, &space)).await?;
        let Some((recorded, generation)) = taken else {
            self.follow_up(daemon, follow_ups).await;
            return Ok(KeptRestart::default());
        };
        // Before the follow-ups, which answer whoever still waits for it.
        let adopted = self.restarts.answers.supersede(generation);
        self.follow_up(daemon, follow_ups).await;
        Ok(KeptRestart {
            earlier: Some(recorded),
            waiting: self.restarts.waiters.take(id, generation),
            adopted,
        })
    }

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

enum Ending {
    /// Its stop never reached the agent.
    BeginsAgain,
    /// It goes on until the stopped agent's processes exit and the agent runs again.
    GoesOn,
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

async fn recorded_outcome(answer: RecordedAnswer) -> Result<RestartOutcome> {
    (answer.await)
        .map_err(|_| anyhow!("the daemon dropped the restart"))?
        .map_err(|reason| anyhow!(reason))
}

/// Merges the permission changes of both, `restart`'s winning on a key both
/// set.
fn superseding(earlier: Option<AgentRestart>, restart: AgentRestart) -> AgentRestart {
    let earlier = earlier.and_then(|earlier| earlier.change);
    let change = PermissionChange::then(earlier, restart.change.clone());
    AgentRestart { change, ..restart }
}

fn waits(agent: Agent, waits: RestartWait) -> RestartOutcome {
    RestartOutcome::Waits { agent, waits }
}

fn answered(waiting: Vec<Waiter>, outcome: RestartOutcome) -> Decision {
    answer_all(waiting, &Ok(outcome.clone()));
    Decision::Answered(outcome)
}

#[cfg(test)]
mod tests;
