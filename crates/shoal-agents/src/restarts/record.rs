//! The store side of a space's restarts, each an operation of the agents'
//! operations kind: the one the daemon keeps for later, and the one under
//! way. Each record is a new operation, whose ID tells a newer request's
//! record from the one it replaced. A restart the daemon began records each
//! of its steps until its agent runs again, so a daemon that takes over
//! meanwhile carries it out from its record.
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
use crate::model::AgentRestart;
use shoal_daemon_base::signals::Wake;

/// What a restart's operation keeps: the agent it is for, who asked for it,
/// how the agent restarts, and how far the restart got.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RestartRecord {
    execution: ExecutionId,
    /// None for the user.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    asked_by: Option<SpaceId>,
    restart: StoredRestart,
    /// What keeps the stopped agent's processes from being proven ended,
    /// while the restart waits for them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    waits: Option<String>,
    /// The agent a new wrapper starts, once its wrapper finished.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    renewal: Option<StoredRenewal>,
    /// How many times the daemon began it, which tells a stop that went
    /// undelivered from that of a later attempt.
    #[serde(default, skip_serializing_if = "is_zero")]
    attempt: u32,
    /// Whether the daemon carries it out for a request it answered before,
    /// so its failure alerts once no request is left to hear it, whichever
    /// daemon ends it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    carried_out: bool,
}

fn is_zero(attempt: &u32) -> bool {
    *attempt == 0
}

impl RestartRecord {
    /// The record that follows its agent to `execution`.
    pub(super) fn following(&self, execution: &ExecutionId) -> Self {
        Self {
            execution: execution.to_owned(),
            ..self.clone()
        }
    }

    /// The record of a restart under way that takes `request` too: how it
    /// restarts comes from the request, and their permission changes merge
    /// key by key, the request's winning. One that the daemon carries out
    /// brings who asked for it.
    pub(super) fn joined(&self, request: &Recorded, waiter: Waiter) -> Self {
        let carried = matches!(waiter, Waiter::Action(_));
        let asked_by = match carried {
            true => &request.asked_by,
            false => &self.asked_by,
        };
        let request = &request.restart;
        let change = PermissionChange::then(self.restart.change.clone(), request.change.clone());
        Self {
            restart: StoredRestart::from(&AgentRestart {
                change,
                ..request.clone()
            }),
            asked_by: asked_by.clone(),
            carried_out: self.carried_out || carried,
            ..self.clone()
        }
    }

    /// How many times the daemon began the restart.
    pub(super) fn attempt(&self) -> u32 {
        self.attempt
    }

    /// The record of a restart the daemon begins once more, for `waiter`.
    pub(super) fn begun_again(&self, waiter: Waiter) -> Self {
        Self {
            attempt: self.attempt + 1,
            carried_out: self.carried_out || matches!(waiter, Waiter::Action(_)),
            ..self.clone()
        }
    }

    /// What keeps the stopped agent's processes from being proven ended.
    pub(super) fn waits(&self) -> Option<&str> {
        self.waits.as_deref()
    }

    /// The record of a restart that waits for the stopped agent's
    /// processes, which `issue` keeps from being proven ended.
    pub(super) fn waiting_for(&self, issue: &str) -> Self {
        Self {
            waits: Some(issue.to_owned()),
            ..self.clone()
        }
    }

    /// The record of a restart whose new wrapper starts `agent`, which ran
    /// as the executions of `earlier` before its execution.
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

    /// The agent queue entry that starts the restart's new wrapper, once
    /// recorded.
    pub(super) fn start(&self) -> Option<&QueueEntryId> {
        self.renewal.as_ref()?.entry.as_ref()
    }

    /// The record of a restart whose new wrapper the agent queue entry
    /// `entry` starts.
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

    /// The record of a restart whose agent's restore applied its options.
    pub(super) fn resumed(&self) -> Self {
        Self {
            waits: None,
            renewal: None,
            ..self.clone()
        }
    }
}

/// What a restart's record keeps of its [`AgentRestart`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
struct StoredRestart {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    wait: bool,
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
            wait,
            in_place,
            sequential,
            change,
        } = restart.clone();
        Self {
            wait,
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
            in_place,
            sequential,
            change,
        } = stored;
        Self {
            wait,
            in_place,
            sequential,
            change,
        }
    }
}

/// The agent a restart's new wrapper starts, with the executions it ran as
/// before the one its record names, the earliest first, and the agent queue
/// entry that starts that wrapper once it is recorded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
struct StoredRenewal {
    agent: Agent,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    earlier: Vec<ExecutionId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    entry: Option<QueueEntryId>,
}

/// A restart the daemon took.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recorded {
    pub space_id: SpaceId,
    /// The execution the agent ran as when the restart was asked for, which
    /// one a restart runs it as later followed.
    pub execution: ExecutionId,
    pub restart: AgentRestart,
    /// The space whose process asked for it; none for the user.
    pub asked_by: Option<SpaceId>,
    /// The daemon began it, so it goes on until the agent runs again or
    /// goes.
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
            carried_out: false,
        }
    }
}

/// A restart under way, as its record says how far it got.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnderWay {
    pub state: RestartState,
    pub restart: AgentRestart,
}

/// A restart whose new wrapper has not registered its agent yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Renewal {
    pub space_id: SpaceId,
    /// The execution the agent ran as.
    pub execution: ExecutionId,
    pub agent: Agent,
    /// The executions the agent ran as before, the earliest first.
    pub earlier: Vec<ExecutionId>,
    /// The agent queue entry that starts the new wrapper, once recorded.
    pub entry: Option<QueueEntryId>,
}

/// A restart as its operation records it.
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

/// Every recorded restart, in the order they were recorded.
fn restarts(state: &State) -> Result<Vec<Restart>> {
    (operation_kinds::of_kind::<AgentOperations>(state, AgentOperationKind::Restart).into_iter())
        .map(Restart::read)
        .collect()
}

/// The restarts recorded for the space `id`, in the order they were
/// recorded.
fn of_space(state: &State, id: &SpaceId) -> Result<Vec<Restart>> {
    let operations = operation_kinds::of_subject::<AgentOperations>(state, id).into_iter();
    (operations.filter(|operation| operation.kind == AgentOperationKind::Restart))
        .map(Restart::read)
        .collect()
}

/// The restart recorded for the space `id` first: the one under way, if
/// any.
fn restart(state: &State, id: &SpaceId) -> Result<Option<Restart>> {
    Ok(of_space(state, id)?.into_iter().next())
}

/// The restart the daemon keeps for later for the space `id`, if any.
fn kept(state: &State, id: &SpaceId) -> Result<Option<Restart>> {
    let mut theirs = of_space(state, id)?.into_iter();
    Ok(theirs.find(|restart| restart.state == RestartState::Waiting))
}

/// The restart recorded as `generation`, while it runs.
fn of_generation(state: &State, generation: OperationId) -> Result<Option<Restart>> {
    let operation = operation_kinds::get::<AgentOperations>(state, generation);
    let restart = operation.filter(|operation| operation.kind == AgentOperationKind::Restart);
    restart.map(Restart::read).transpose()
}

/// The restart under way of the agent that runs as `execution`, or ran as
/// it before its wrapper finished for a new one.
fn under_way_of(state: &State, execution: &ExecutionId) -> Result<Option<Restart>> {
    Ok((restarts(state)?.into_iter())
        .find(|restart| restart.is_for(execution) && restart.state.under_way()))
}

/// Decides how `event` changes `restart` and records what the decision
/// changed.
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

/// Decides how `event` changes each restart recorded for the agent that
/// runs as `execution`.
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

/// Keep `recorded` for later, not begun, replacing the restart the space
/// kept, returning the generation it takes. The watcher of turn ends acts
/// on it.
pub fn keep(db: &Write<'_>, recorded: &Recorded) -> Result<(OperationId, FollowUps)> {
    let (generation, replaced) = put(db, recorded)?;
    Ok((generation, replaced.and(FollowUps::wake(Wake::Agents))))
}

/// Record `recorded`, not begun, replacing the restart the space kept,
/// returning the generation it takes.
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

/// One time the daemon began a restart: its generation and how many times
/// it was begun then.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Attempt {
    pub generation: OperationId,
    pub number: u32,
}

/// What a request for a restart of an agent began.
#[derive(Debug)]
pub enum Taken {
    /// This attempt of the restart begins, and the daemon stops the agent
    /// for it next; the request waits for it.
    Begun(Attempt, Receiver),
    /// The restart under way took the request, which waits for it.
    Joined(Receiver),
    /// The restart under way settled how it starts the agent already, so
    /// the request waits for the agent to run first, and so do those it
    /// adopted.
    Settled(Adopted),
}

/// Take `recorded`, a request to restart the agent that runs as its
/// execution, which `claim` carries out. The restart under way takes it
/// until it settles, replacing the restart of `generation` that the daemon
/// kept for it, if any. Otherwise the restart of `generation`, or else a new
/// record, begins. `waiter`, which waits for it, and those that `adopted`
/// from the restart it supersedes, are added to `answers` in the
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
        let taken = Taken::Joined(answers.wait(under_way.id, waiter));
        let replaced = match generation {
            Some(generation) => take_generation(tx, generation)?,
            None => FollowUps::default(),
        };
        return Ok((taken, joined.and(replaced)));
    }
    let (generation, put) = match generation {
        Some(generation) => (generation, FollowUps::default()),
        None => put(tx, recorded)?,
    };
    let begun = begin(tx, generation, waiter, claim)?;
    answers.adopt(generation, adopted);
    let number =
        of_generation(&tx.state(), generation)?.map_or(0, |restart| restart.record.attempt());
    let attempt = Attempt { generation, number };
    let taken = Taken::Begun(attempt, answers.wait(generation, waiter));
    Ok((taken, put.and(begun)))
}

/// The restart the daemon kept for later for the space `id`, with its
/// generation, which it no longer keeps; one under way goes on.
pub fn take(db: &Write<'_>, id: &SpaceId) -> Result<(Option<(Recorded, OperationId)>, FollowUps)> {
    let Some(restart) = kept(&db.state(), id)? else {
        return Ok((None, FollowUps::default()));
    };
    let follow_ups = change(db, &restart, &Event::Ended)?;
    Ok((Some((restart.recorded(), restart.id)), follow_ups))
}

/// The generations of the restarts recorded for the space `id`.
pub fn generations(state: &State, id: &SpaceId) -> Result<HashSet<OperationId>> {
    Ok(of_space(state, id)?
        .iter()
        .map(|restart| restart.id)
        .collect())
}

/// The restart recorded first for the space `id`, with its generation, if
/// it has one: the one under way, if any.
pub fn find_generation(state: &State, id: &SpaceId) -> Result<Option<(Recorded, OperationId)>> {
    Ok(restart(state, id)?.map(|restart| (restart.recorded(), restart.id)))
}

/// Forget the restart of `generation`, which ended, unless a newer
/// request's record replaced it already.
pub fn take_generation(db: &Write<'_>, generation: OperationId) -> Result<FollowUps> {
    match of_generation(&db.state(), generation)? {
        Some(restart) => change(db, &restart, &Event::Ended),
        None => Ok(FollowUps::default()),
    }
}

/// Forget the restart of `generation`, whose action ended, as
/// [`take_generation`] does. One that ended for `failure` leaves its alert,
/// unless the write that failed it recorded that already.
pub fn end_kept(
    tx: &Write<'_>,
    generation: OperationId,
    failure: Option<&str>,
    failures: &Failures,
) -> Result<FollowUps> {
    let Some(restart) = of_generation(&tx.state(), generation)? else {
        return Ok(FollowUps::default());
    };
    let ended = change(tx, &restart, &Event::Ended)?;
    match failure {
        Some(reason) => {
            Ok(ended.and(failures.alert(tx, &restart.recorded(), generation, reason)?))
        }
        None => Ok(ended),
    }
}

/// End `restart`, if it is under way, for `reason`, with its alert.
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
    if !restart.record.carried_out {
        return Ok(ended);
    }
    Ok(ended.and(failures.alert(tx, &restart.recorded(), restart.id, reason)?))
}

/// End the restart of `generation`, which stopped no agent, for `reason`.
pub fn fail(
    tx: &Write<'_>,
    generation: OperationId,
    reason: &str,
    failures: &Failures,
) -> Result<FollowUps> {
    match of_generation(&tx.state(), generation)? {
        Some(restart) => end_failed(tx, &restart, reason, failures),
        None => Ok(FollowUps::default()),
    }
}

/// End the restart under way of the agent that runs as `execution`, if any,
/// for `reason`.
pub fn fail_execution(
    tx: &Write<'_>,
    execution: &ExecutionId,
    reason: &str,
    failures: &Failures,
) -> Result<FollowUps> {
    match under_way_of(&tx.state(), execution)? {
        Some(restart) => end_failed(tx, &restart, reason, failures),
        None => Ok(FollowUps::default()),
    }
}

/// Mark the restart of `generation` as begun for `waiter`, which `claim`
/// carries out when the daemon acts on its own, before it stops the agent. A
/// wrapper that reattaches to the next daemon continues it.
pub fn begin(
    db: &Write<'_>,
    generation: OperationId,
    waiter: Waiter,
    claim: Option<ClaimId>,
) -> Result<FollowUps> {
    let Some(restart) = of_generation(&db.state(), generation)? else {
        return Ok(FollowUps::default());
    };
    let follow_ups = change(db, &restart, &Event::Begin(waiter))?;
    if let Some(claim) = claim {
        AgentOperations::claim(db, generation, claim.into())?;
    }
    Ok(follow_ups)
}

/// Record `recorded` as begun, without a request that waits for it, as
/// for a restart whose request ended with the daemon that took it.
fn put_begun(db: &Write<'_>, recorded: &Recorded) -> Result<FollowUps> {
    let generation = AgentOperations::start(
        db,
        &recorded.space_id,
        AgentOperationKind::Restart,
        RestartState::Waiting,
        AgentOperation::Restart(recorded.record()),
    );
    begin(db, generation, Waiter::Request, None)
}

/// Continue the restart of the agent that runs as `execution` in the space
/// `space_id`, whose wrapper reattached waiting for the restart's restore:
/// the one under way, settled again when the resume it recorded never
/// reached the wrapper, or else, when none stopped the agent, one in a new
/// wrapper.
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
        restart: AgentRestart::default(),
        asked_by: None,
        begun: false,
    };
    put_begun(tx, &recorded)
}

/// Decides how `event` changes the restart under way of the agent that
/// runs as `execution`, if any.
pub fn step(tx: &Write<'_>, execution: &ExecutionId, event: &Event<'_>) -> Result<FollowUps> {
    match under_way_of(&tx.state(), execution)? {
        Some(restart) => change(tx, &restart, event),
        None => Ok(FollowUps::default()),
    }
}

/// The restart under way of the agent that runs as `execution`, or ran as
/// it before its wrapper finished for a new one.
pub fn under_way(state: &State, execution: &ExecutionId) -> Result<Option<UnderWay>> {
    Ok(under_way_of(state, execution)?.map(|restart| UnderWay {
        state: restart.state,
        restart: restart.record.restart.into(),
    }))
}

/// What a restart that a stop or completion cancelled ends with.
pub const CANCELLED: &str = "the restart was cancelled";

/// Cancel the restart under way of the agent that runs as `execution`, if
/// any, as a stop of the agent does.
pub fn cancel(tx: &Write<'_>, execution: &ExecutionId, failures: &Failures) -> Result<FollowUps> {
    fail_execution(tx, execution, CANCELLED, failures)
}

/// Settle how the restart under way of the agent that runs as `execution`
/// starts it again, which a newer request no longer changes. Returns how,
/// unless no restart is under way.
pub fn settle(
    tx: &Write<'_>,
    execution: &ExecutionId,
) -> Result<Option<(AgentRestart, FollowUps)>> {
    let Some(restart) = under_way_of(&tx.state(), execution)? else {
        return Ok(None);
    };
    let follow_ups = change(tx, &restart, &Event::Settle)?;
    Ok(Some((restart.record.restart.into(), follow_ups)))
}

/// Let `attempt` of a restart begin again, as the agent's wrapper still
/// runs the agent it never stopped, or end the restart once that attempt
/// resumed the agent already. A restart begun since, or begun again,
/// stays.
pub fn undelivered(db: &Write<'_>, attempt: Attempt) -> Result<FollowUps> {
    match of_generation(&db.state(), attempt.generation)? {
        Some(restart) => change(db, &restart, &Event::Undelivered(attempt.number)),
        None => Ok(FollowUps::default()),
    }
}

/// The attempt of the restart under way of the agent that runs as
/// `execution`, if any.
pub fn under_way_attempt(state: &State, execution: &ExecutionId) -> Result<Option<Attempt>> {
    Ok(under_way_of(state, execution)?.map(|restart| Attempt {
        generation: restart.id,
        number: restart.record.attempt(),
    }))
}

/// End the restart under way of the agent that ran as `execution`, whose
/// wrapper finished without a new one to start it.
pub fn execution_ended(
    tx: &Write<'_>,
    execution: &ExecutionId,
    failures: &Failures,
) -> Result<FollowUps> {
    match under_way_of(&tx.state(), execution)? {
        Some(restart) if restart.state != RestartState::Renewing => {
            end_failed(tx, &restart, "the agent did not start again", failures)
        }
        _ => Ok(FollowUps::default()),
    }
}

/// End the restart under way of the agent that ran as `execution`, whose
/// wrapper the daemon forgot without its report, whatever step it stands
/// at: no wrapper finishes the hand-over to a new one.
pub fn wrapper_lost(
    tx: &Write<'_>,
    execution: &ExecutionId,
    failures: &Failures,
) -> Result<FollowUps> {
    fail_execution(tx, execution, "the agent's wrapper ended", failures)
}

/// The new wrapper that the agent queue entry `entry` started registered
/// its agent as `to`: its restart applied its options, the restarts kept
/// for the agent follow it, and `to` records the executions the agent ran
/// as before.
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

/// The restarts whose new wrapper has not registered their agent yet.
pub fn renewals(state: &State) -> Result<Vec<Renewal>> {
    Ok(restarts(state)?
        .iter()
        .filter_map(Restart::renewal)
        .collect())
}

/// The spaces whose agent a restart starts in a new wrapper that has not
/// registered it yet.
pub fn renewing_spaces(state: &State) -> Result<HashSet<SpaceId>> {
    Ok(renewals(state)?
        .into_iter()
        .map(|renewal| renewal.space_id)
        .collect())
}

/// The restart the daemon keeps for later for the space `id`: how its agent
/// restarts once the daemon acts on it.
pub fn current(state: &State, id: &SpaceId) -> Result<Option<AgentRestart>> {
    Ok(kept(state, id)?.map(|restart| restart.record.restart.into()))
}

/// Every recorded restart, in the order they were recorded.
pub fn all(state: &State) -> Result<Vec<Recorded>> {
    Ok(restarts(state)?.iter().map(Restart::recorded).collect())
}

/// Whether a restart the daemon began replaces the agent of the space `id`.
pub fn restarting(state: &State, id: &SpaceId) -> Result<bool> {
    Ok((of_space(state, id)?.iter()).any(|restart| restart.state.under_way()))
}

/// The spaces `among` covers whose agent a restart the daemon began
/// replaces.
pub fn restarting_among(state: &State, among: &Among) -> Result<HashSet<SpaceId>> {
    let begun = (restarts(state)?.into_iter())
        .filter(|restart| restart.state.under_way())
        .filter(|restart| among.ids().contains(&restart.space_id));
    Ok(begun.map(|restart| restart.space_id).collect())
}

#[cfg(test)]
pub(crate) mod tests;
