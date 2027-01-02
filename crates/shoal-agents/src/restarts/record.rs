//! Each record is a new operation, whose ID tells a newer request's record from
//! the one it replaced. A restart the daemon began records each of its steps
//! until its agent runs again, so a daemon that takes over meanwhile carries it
//! out from its record.
use anyhow::{Result, ensure};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_daemon_base::claims::ClaimId;
use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
use shoal_protocol::config::permissions::PermissionChange;
use shoal_store::among::Among;
use shoal_store::operation_kinds::{self, StoredOperation};
use shoal_store::operations::OperationId;
use shoal_store::transitions::Transition;
use shoal_store::{State, Write};
use std::collections::HashSet;

use super::answers::{Adopted, Answers, Receiver, Waiter};
use super::decide::{Event, Next, decide};
use super::failures::{Failures, Reason};
use super::steps::{RestartState, RestartSteps};
use crate::agent::Agent;
use crate::agent_operations::{AgentOperation, AgentOperationKind, AgentOperations};
use crate::follow_ups::FollowUps;
use crate::model::{AgentRestart, RestartBrief};
use shoal_daemon_base::signals::Wake;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RestartRecord {
    execution: ExecutionId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    asked_by: Option<SpaceId>,
    restart: StoredRestart,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    waits: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    renewal: Option<StoredRenewal>,
    /// Tells a stop that went undelivered from that of a later attempt.
    #[serde(default, skip_serializing_if = "is_zero")]
    attempt: u32,
}

fn is_zero(attempt: &u32) -> bool {
    *attempt == 0
}

impl RestartRecord {
    pub(super) fn following(&self, execution: &ExecutionId) -> Self {
        Self {
            execution: execution.to_owned(),
            ..self.clone()
        }
    }

    /// A kept restart brings who asked for it.
    pub(super) fn joined(&self, request: &Recorded, waiter: Waiter) -> Self {
        let asked_by = match waiter {
            Waiter::Action(_) => &request.asked_by,
            Waiter::Request => &self.asked_by,
        };
        let request = &request.restart;
        let change = PermissionChange::then(self.restart.change.clone(), request.change.clone());
        Self {
            restart: StoredRestart::from(&AgentRestart {
                change,
                ..request.clone()
            }),
            asked_by: asked_by.clone(),
            ..self.clone()
        }
    }

    pub(super) fn attempt(&self) -> u32 {
        self.attempt
    }

    pub(super) fn begun_again(&self) -> Self {
        Self {
            attempt: self.attempt + 1,
            ..self.clone()
        }
    }

    pub(super) fn waits(&self) -> Option<&str> {
        self.waits.as_deref()
    }

    pub(super) fn waiting_for(&self, issue: &str) -> Self {
        Self {
            waits: Some(issue.to_owned()),
            ..self.clone()
        }
    }

    pub(super) fn handed_over(&self, agent: &Agent, earlier: &[ExecutionId]) -> Self {
        Self {
            waits: None,
            renewal: Some(StoredRenewal {
                agent: agent.clone(),
                earlier: earlier.to_vec(),
                entry: None,
            }),
            ..self.clone()
        }
    }

    pub(super) fn start(&self) -> Option<&QueueEntryId> {
        self.renewal.as_ref()?.entry.as_ref()
    }

    pub(super) fn started_by(&self, entry: &QueueEntryId) -> Self {
        let renewal = (self.renewal.clone()).map(|renewal| StoredRenewal {
            entry: Some(entry.to_owned()),
            ..renewal
        });
        Self {
            renewal,
            ..self.clone()
        }
    }

    pub(super) fn resumed(&self) -> Self {
        Self {
            waits: None,
            renewal: None,
            ..self.clone()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
struct StoredRestart {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    wait: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    fresh: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    prompt: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    in_place: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    sequential: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    change: Option<PermissionChange>,
}

impl From<&AgentRestart> for StoredRestart {
    fn from(restart: &AgentRestart) -> Self {
        let AgentRestart {
            now,
            fresh,
            prompt,
            in_place,
            sequential,
            change,
        } = restart.clone();
        Self {
            wait: !now,
            fresh,
            prompt,
            in_place,
            sequential,
            change,
        }
    }
}

impl From<StoredRestart> for AgentRestart {
    fn from(stored: StoredRestart) -> Self {
        let StoredRestart {
            wait,
            fresh,
            prompt,
            in_place,
            sequential,
            change,
        } = stored;
        Self {
            now: !wait,
            fresh,
            prompt,
            in_place,
            sequential,
            change,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
struct StoredRenewal {
    agent: Agent,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    earlier: Vec<ExecutionId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    entry: Option<QueueEntryId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recorded {
    pub space_id: SpaceId,
    /// The execution the agent ran as when the restart was asked for, or as
    /// which a restart runs it since.
    pub execution: ExecutionId,
    pub restart: AgentRestart,
    pub asked_by: Option<SpaceId>,
    pub begun: bool,
}

impl Recorded {
    fn record(&self) -> RestartRecord {
        RestartRecord {
            execution: self.execution.clone(),
            asked_by: self.asked_by.clone(),
            restart: StoredRestart::from(&self.restart),
            waits: None,
            renewal: None,
            attempt: 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnderWay {
    pub state: RestartState,
    pub restart: AgentRestart,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Renewal {
    pub space_id: SpaceId,
    pub execution: ExecutionId,
    pub agent: Agent,
    pub earlier: Vec<ExecutionId>,
    pub entry: Option<QueueEntryId>,
}

struct Restart {
    id: OperationId,
    space_id: SpaceId,
    state: RestartState,
    record: RestartRecord,
}

impl Restart {
    fn read(
        operation: &StoredOperation<SpaceId, AgentOperationKind, AgentOperation>,
    ) -> Result<Self> {
        let state = operation.state()?;
        let AgentOperation::Restart(record) = operation.record.clone();
        Ok(Self {
            id: operation.id,
            space_id: operation.subject.clone(),
            state,
            record,
        })
    }

    fn recorded(&self) -> Recorded {
        let record = self.record.clone();
        Recorded {
            space_id: self.space_id.clone(),
            execution: record.execution,
            restart: record.restart.into(),
            asked_by: record.asked_by,
            begun: self.state.under_way(),
        }
    }

    fn is_for(&self, execution: &ExecutionId) -> bool {
        self.record.execution == *execution
    }

    fn renewal(&self) -> Option<Renewal> {
        let renewal = self.record.renewal.clone()?;
        (self.state == RestartState::Renewing).then(|| Renewal {
            space_id: self.space_id.clone(),
            execution: self.record.execution.clone(),
            agent: renewal.agent,
            earlier: renewal.earlier,
            entry: renewal.entry,
        })
    }
}

fn restarts(state: &State) -> Result<Vec<Restart>> {
    (operation_kinds::of_kind::<AgentOperations>(state, AgentOperationKind::Restart).into_iter())
        .map(Restart::read)
        .collect()
}

fn of_space(state: &State, id: &SpaceId) -> Result<Vec<Restart>> {
    let operations = operation_kinds::of_subject::<AgentOperations>(state, id).into_iter();
    (operations.filter(|operation| operation.kind == AgentOperationKind::Restart))
        .map(Restart::read)
        .collect()
}

fn restart(state: &State, id: &SpaceId) -> Result<Option<Restart>> {
    Ok(of_space(state, id)?.into_iter().next())
}

fn kept(state: &State, id: &SpaceId) -> Result<Option<Restart>> {
    let mut theirs = of_space(state, id)?.into_iter();
    Ok(theirs.find(|restart| restart.state == RestartState::Waiting))
}

fn of_generation(state: &State, generation: OperationId) -> Result<Option<Restart>> {
    let operation = operation_kinds::get::<AgentOperations>(state, generation);
    let restart = operation.filter(|operation| operation.kind == AgentOperationKind::Restart);
    restart.map(Restart::read).transpose()
}

fn under_way_of(state: &State, execution: &ExecutionId) -> Result<Option<Restart>> {
    Ok((restarts(state)?.into_iter())
        .find(|restart| restart.is_for(execution) && restart.state.under_way()))
}

fn change(tx: &Write<'_>, restart: &Restart, event: &Event<'_>) -> Result<FollowUps> {
    let decision = decide(restart.state, &restart.record, event);
    let id = restart.id;
    let answered = match decision.answer {
        Some(answer) => FollowUps::answer(id, answer),
        None => FollowUps::default(),
    };
    let follow_ups = decision.follow_ups.and(answered);
    match decision.next {
        Next::Finish => {
            AgentOperations::finish(tx, id);
            return Ok(follow_ups);
        }
        Next::Stay => {}
        Next::Move(to) => {
            let moved = RestartSteps::transition(tx, &id, &[restart.state], to)?;
            ensure!(
                moved == Transition::Moved,
                "restart {id} changed while its decision was recorded"
            );
        }
    }
    if let Some(record) = decision.record {
        AgentOperations::rewrite(tx, id, AgentOperation::Restart(record))?;
    }
    Ok(follow_ups)
}

fn change_of_execution(
    tx: &Write<'_>,
    execution: &ExecutionId,
    event: &Event<'_>,
) -> Result<FollowUps> {
    let mut theirs = restarts(&tx.state())?
        .into_iter()
        .filter(|restart| restart.is_for(execution));
    theirs.try_fold(FollowUps::default(), |follow_ups, restart| {
        Ok(follow_ups.and(change(tx, &restart, event)?))
    })
}

pub(crate) fn require_restartable(state: &State, request: &Recorded) -> Result<()> {
    use shoal_protocol::space_state::AgentStage;
    let agent = if under_way_of(state, &request.execution)?.is_some() {
        AgentStage::Restarting
    } else if shoal_store::executions::get(state, &request.execution)
        .is_some_and(|row| row.space_id == request.space_id && row.state.connected())
    {
        AgentStage::Running { turn: None }
    } else {
        AgentStage::None
    };
    ensure!(
        shoal_protocol::target_checks::restartable(&agent),
        "no connected agent runs execution {}",
        request.execution
    );
    Ok(())
}

pub fn keep(db: &Write<'_>, recorded: &Recorded) -> Result<(OperationId, FollowUps)> {
    let (generation, replaced) = put(db, recorded)?;
    Ok((generation, replaced.and(FollowUps::wake(Wake::Agents))))
}

pub(super) fn put(db: &Write<'_>, recorded: &Recorded) -> Result<(OperationId, FollowUps)> {
    let (_, replaced) = take(db, &recorded.space_id)?;
    let generation = AgentOperations::start(
        db,
        &recorded.space_id,
        AgentOperationKind::Restart,
        RestartState::Waiting,
        AgentOperation::Restart(recorded.record()),
    );
    Ok((generation, replaced))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Attempt {
    pub generation: OperationId,
    pub number: u32,
}

#[derive(Debug)]
pub enum Taken {
    Begun(Attempt, Receiver),
    Joined(Receiver),
    /// The restart under way settled how it starts the agent already, so the
    /// request waits for the agent to run first, and so do those it adopted.
    Settled(Adopted),
    /// The agent started a turn first, which the restart waits for. The record
    /// waits, or none is kept yet.
    TurnStarted(Adopted),
}

/// The restart under way takes the request until it settles, replacing the
/// restart of `generation` that the daemon kept, if any. Otherwise the restart
/// of `generation`, or else a new record, begins, unless it waits for a turn
/// that started since. `waiter` and `adopted` are added to `answers` in the
/// transaction.
pub fn request(
    tx: &Write<'_>,
    recorded: &Recorded,
    generation: Option<OperationId>,
    claim: Option<ClaimId>,
    (answers, waiter, adopted): (&Answers, Waiter, Adopted),
) -> Result<(Taken, FollowUps)> {
    if let Some(under_way) = under_way_of(&tx.state(), &recorded.execution)? {
        let joined = change(tx, &under_way, &Event::Join(recorded, waiter))?;
        if under_way.state != RestartState::Begun {
            return Ok((Taken::Settled(adopted), joined));
        }
        answers.adopt(under_way.id, adopted);
        let taken = Taken::Joined(answers.wait(under_way.id, waiter, recorded.asked_by.clone()));
        let replaced = match generation {
            Some(generation) => take_generation(tx, generation)?,
            None => FollowUps::default(),
        };
        return Ok((taken, joined.and(replaced)));
    }
    if waits_for_turn(&tx.state(), recorded) {
        return Ok((Taken::TurnStarted(adopted), FollowUps::default()));
    }
    let (generation, put) = match generation {
        Some(generation) => (generation, FollowUps::default()),
        None => put(tx, recorded)?,
    };
    let begun = begin(tx, generation, claim)?;
    answers.adopt(generation, adopted);
    let number =
        of_generation(&tx.state(), generation)?.map_or(0, |restart| restart.record.attempt());
    let attempt = Attempt { generation, number };
    let taken = Taken::Begun(
        attempt,
        answers.wait(generation, waiter, recorded.asked_by.clone()),
    );
    Ok((taken, put.and(begun)))
}

fn waits_for_turn(state: &State, recorded: &Recorded) -> bool {
    !recorded.restart.now && !crate::first_turns::between_turns(state, &recorded.space_id)
}

pub fn take(db: &Write<'_>, id: &SpaceId) -> Result<(Option<(Recorded, OperationId)>, FollowUps)> {
    let Some(restart) = kept(&db.state(), id)? else {
        return Ok((None, FollowUps::default()));
    };
    let follow_ups = change(db, &restart, &Event::Ended(None))?;
    Ok((Some((restart.recorded(), restart.id)), follow_ups))
}

pub fn generations(state: &State, id: &SpaceId) -> Result<HashSet<OperationId>> {
    Ok(of_space(state, id)?
        .iter()
        .map(|restart| restart.id)
        .collect())
}

pub fn find_generation(state: &State, id: &SpaceId) -> Result<Option<(Recorded, OperationId)>> {
    Ok(restart(state, id)?.map(|restart| (restart.recorded(), restart.id)))
}

/// A newer request's record may have replaced it already.
pub fn take_generation(db: &Write<'_>, generation: OperationId) -> Result<FollowUps> {
    match of_generation(&db.state(), generation)? {
        Some(restart) => change(db, &restart, &Event::Ended(None)),
        None => Ok(FollowUps::default()),
    }
}

/// One that ended for `failure` leaves its alert, unless the write that failed
/// it recorded that already.
pub fn end_kept(
    tx: &Write<'_>,
    generation: OperationId,
    failure: Option<&str>,
    failures: &Failures,
) -> Result<FollowUps> {
    let Some(restart) = of_generation(&tx.state(), generation)? else {
        return Ok(FollowUps::default());
    };
    let ended = change(tx, &restart, &Event::Ended(failure.map(Reason)))?;
    match failure {
        Some(reason) => Ok(ended.and(failures.alert(
            tx,
            &restart.recorded(),
            (generation, &[generation]),
            reason,
        )?)),
        None => Ok(ended),
    }
}

/// From here on the agent starts only as its restart asked. A retry would
/// continue the turn that leaves behind.
fn take_brief(tx: &Write<'_>, restart: &Restart) -> Result<FollowUps> {
    let options = AgentRestart::from(restart.record.restart.clone());
    let Some(brief) = options.brief() else {
        return Ok(FollowUps::default());
    };
    crate::turn_retry::cancel(tx, &restart.space_id);
    crate::saved_agents::rows::restart_with(tx, &restart.record.execution, &brief)
}

/// One that stopped the agent leaves it saved as the restart would have
/// started it, so `shoal resume` carries out the rest.
fn end_broken(
    tx: &Write<'_>,
    restart: &Restart,
    reason: &str,
    failures: &Failures,
) -> Result<FollowUps> {
    let briefed = match restart.state {
        RestartState::Begun => take_brief(tx, restart)?,
        _ => FollowUps::default(),
    };
    Ok(briefed.and(end_failed(tx, restart, reason, failures)?))
}

fn end_failed(
    tx: &Write<'_>,
    restart: &Restart,
    reason: &str,
    failures: &Failures,
) -> Result<FollowUps> {
    if !restart.state.under_way() {
        return Ok(FollowUps::default());
    }
    let ended = change(tx, restart, &Event::Failed(Reason(reason)))?;
    let kept = failures.answers.acted_on(restart.id);
    Ok(ended.and(failures.alert(tx, &restart.recorded(), (restart.id, &kept), reason)?))
}

pub fn fail(
    tx: &Write<'_>,
    generation: OperationId,
    reason: &str,
    failures: &Failures,
) -> Result<FollowUps> {
    match of_generation(&tx.state(), generation)? {
        Some(restart) => end_broken(tx, &restart, reason, failures),
        None => Ok(FollowUps::default()),
    }
}

pub fn fail_execution(
    tx: &Write<'_>,
    execution: &ExecutionId,
    reason: &str,
    failures: &Failures,
) -> Result<FollowUps> {
    match under_way_of(&tx.state(), execution)? {
        Some(restart) => end_broken(tx, &restart, reason, failures),
        None => Ok(FollowUps::default()),
    }
}

/// Recorded before the daemon stops the agent, so a wrapper that reattaches to
/// the next daemon continues the restart.
pub fn begin(db: &Write<'_>, generation: OperationId, claim: Option<ClaimId>) -> Result<FollowUps> {
    let Some(restart) = of_generation(&db.state(), generation)? else {
        return Ok(FollowUps::default());
    };
    let follow_ups = change(db, &restart, &Event::Begin)?;
    if let Some(claim) = claim {
        AgentOperations::claim(db, generation, claim.into())?;
    }
    Ok(follow_ups)
}

fn put_begun(db: &Write<'_>, recorded: &Recorded) -> Result<FollowUps> {
    let generation = AgentOperations::start(
        db,
        &recorded.space_id,
        AgentOperationKind::Restart,
        RestartState::Waiting,
        AgentOperation::Restart(recorded.record()),
    );
    begin(db, generation, None)
}

/// Settles the restart under way again when the resume it recorded never
/// reached the wrapper. When no restart stopped the agent, one in a new wrapper
/// begins.
pub fn reattached(
    tx: &Write<'_>,
    space_id: &SpaceId,
    execution: &ExecutionId,
) -> Result<FollowUps> {
    if let Some(restart) = under_way_of(&tx.state(), execution)? {
        return change(tx, &restart, &Event::Unresumed);
    }
    let recorded = Recorded {
        space_id: space_id.to_owned(),
        execution: execution.to_owned(),
        restart: AgentRestart {
            now: true,
            ..AgentRestart::default()
        },
        asked_by: None,
        begun: false,
    };
    put_begun(tx, &recorded)
}

pub fn step(tx: &Write<'_>, execution: &ExecutionId, event: &Event<'_>) -> Result<FollowUps> {
    match under_way_of(&tx.state(), execution)? {
        Some(restart) => change(tx, &restart, event),
        None => Ok(FollowUps::default()),
    }
}

pub fn under_way(state: &State, execution: &ExecutionId) -> Result<Option<UnderWay>> {
    Ok(under_way_of(state, execution)?.map(|restart| UnderWay {
        state: restart.state,
        restart: restart.record.restart.into(),
    }))
}

pub const CANCELLED: &str = "the restart was cancelled";

pub fn cancel(tx: &Write<'_>, execution: &ExecutionId, failures: &Failures) -> Result<FollowUps> {
    match under_way_of(&tx.state(), execution)? {
        Some(restart) => end_failed(tx, &restart, CANCELLED, failures),
        None => Ok(FollowUps::default()),
    }
}

pub fn settle(
    tx: &Write<'_>,
    execution: &ExecutionId,
) -> Result<Option<(AgentRestart, FollowUps)>> {
    let Some(restart) = under_way_of(&tx.state(), execution)? else {
        return Ok(None);
    };
    let follow_ups = change(tx, &restart, &Event::Settle)?.and(take_brief(tx, &restart)?);
    Ok(Some((restart.record.restart.into(), follow_ups)))
}

/// How the restart under way would have started the agent, until it did.
pub fn brief_to_start(state: &State, execution: &ExecutionId) -> Result<Option<RestartBrief>> {
    Ok(under_way_of(state, execution)?
        .filter(|restart| matches!(restart.state, RestartState::Begun | RestartState::Settled))
        .and_then(|restart| AgentRestart::from(restart.record.restart).brief()))
}

pub fn undelivered(db: &Write<'_>, attempt: Attempt) -> Result<FollowUps> {
    match of_generation(&db.state(), attempt.generation)? {
        Some(restart) => change(db, &restart, &Event::Undelivered(attempt.number)),
        None => Ok(FollowUps::default()),
    }
}

pub fn under_way_attempt(state: &State, execution: &ExecutionId) -> Result<Option<Attempt>> {
    Ok(under_way_of(state, execution)?.map(|restart| Attempt {
        generation: restart.id,
        number: restart.record.attempt(),
    }))
}

pub fn execution_ended(
    tx: &Write<'_>,
    execution: &ExecutionId,
    failures: &Failures,
) -> Result<FollowUps> {
    match under_way_of(&tx.state(), execution)? {
        Some(restart) if restart.state != RestartState::Renewing => {
            end_broken(tx, &restart, "the agent did not start again", failures)
        }
        _ => Ok(FollowUps::default()),
    }
}

/// Ends the restart at whatever step it stands: no wrapper finishes the
/// hand-over to a new one.
pub fn wrapper_lost(
    tx: &Write<'_>,
    execution: &ExecutionId,
    failures: &Failures,
) -> Result<FollowUps> {
    fail_execution(tx, execution, "the agent's wrapper ended", failures)
}

/// The restarts kept for the agent follow it to `to`.
pub fn registered(tx: &Write<'_>, entry: &QueueEntryId, to: &ExecutionId) -> Result<FollowUps> {
    let renewing = (restarts(&tx.state())?.into_iter()).find_map(|restart| {
        let renewal = restart.renewal()?;
        (renewal.entry.as_ref() == Some(entry)).then_some((restart, renewal))
    });
    let Some((restart, renewal)) = renewing else {
        return Ok(FollowUps::default());
    };
    let registered = change(tx, &restart, &Event::Registered(to))?;
    let followed = change_of_execution(tx, &renewal.execution, &Event::Followed(to))?;
    let mut restarted_from = renewal.earlier;
    restarted_from.push(renewal.execution);
    crate::executions::registrations::record_restarted_from(tx, to, restarted_from);
    Ok(registered.and(followed))
}

pub fn renewals(state: &State) -> Result<Vec<Renewal>> {
    Ok(restarts(state)?
        .iter()
        .filter_map(Restart::renewal)
        .collect())
}

pub fn renewing_spaces(state: &State) -> Result<HashSet<SpaceId>> {
    Ok(renewals(state)?
        .into_iter()
        .map(|renewal| renewal.space_id)
        .collect())
}

pub fn current(state: &State, id: &SpaceId) -> Result<Option<AgentRestart>> {
    Ok(kept(state, id)?.map(|restart| restart.record.restart.into()))
}

pub fn all(state: &State) -> Result<Vec<Recorded>> {
    Ok(restarts(state)?.iter().map(Restart::recorded).collect())
}

pub fn restarting(state: &State, id: &SpaceId) -> Result<bool> {
    Ok((of_space(state, id)?.iter()).any(|restart| restart.state.under_way()))
}

pub fn restarting_among(state: &State, among: &Among) -> Result<HashSet<SpaceId>> {
    let begun = (restarts(state)?.into_iter())
        .filter(|restart| restart.state.under_way())
        .filter(|restart| among.ids().contains(&restart.space_id));
    Ok(begun.map(|restart| restart.space_id).collect())
}

#[cfg(test)]
pub(crate) mod tests;
