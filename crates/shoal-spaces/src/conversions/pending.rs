use anyhow::{Result, bail, ensure};
use schemars::JsonSchema;
use serde::de::{Deserializer, Error as _};
use serde::{Deserialize, Serialize};
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_store::operation_kinds;
use shoal_store::operations::OperationId;
use shoal_store::space_records::SpaceKind;
use shoal_store::transitions::Transition;
use shoal_store::watches::{Interest, Route};
use shoal_store::{Key, State, Write};

use super::decide::{Decision, Effect, Event, Next};
use super::handoff::Taking;
use super::record::ChatRow;
use super::steps::{Step, ToAgentSteps, ToChatSteps, ToWorkspaceSteps};
use crate::follow_ups::FollowUps;
use crate::space_operations::{SpaceOperation, SpaceOperationRecord, SpaceOperations};
use crate::{
    agent::Agent,
    config::{modes::ModeName, permissions::PermissionsConfig},
    sessions::Origin,
    spaces::sessions::Leaving,
    state::SpaceOperationKind,
};
use shoal_daemon_base::signals::Wake;

/// The agent still runs where the space was, until its turn ends. Its
/// operation keeps its kind in a column, and its record tells the kinds
/// apart by their fields.
#[derive(Debug, Clone, Serialize, JsonSchema)]
#[serde(untagged)]
pub enum Pending {
    Workspace(ToWorkspace),
    Chat(ToChat),
    Agent(ToAgent),
}

/// A chat that became a workspace. The row the chat had gives its running
/// agent, and gives the chat back should the workspace's worktree fail. The
/// agent runs as `execution`, whose session files hold its session and
/// under which its last session in the workspace is kept.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ToWorkspace {
    pub mode: ModeName,
    pub chat: Box<ChatRow>,
    pub execution: ExecutionId,
    /// The agent waits for this preparation to end, post-setup hook
    /// included.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preparation: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hook_failure: Option<String>,
    /// A stop that keeps the agent down until `shoal resume` held it, as
    /// when a move's step kept the stop from handing it over: the hand-over
    /// then leaves it stopped.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub held: bool,
    #[serde(default, skip_serializing_if = "Carrying::is_default")]
    pub carrying: Carrying,
    /// Recorded by the hand-over.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restart: Option<Box<Restart>>,
}

/// The agent's details outlive its execution, as when the agent exits
/// first. A stop that keeps the workspace's agents down until `shoal
/// resume` `held` it: the workspace still becomes the chat, which stays
/// stopped.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ToChat {
    pub chat: Box<ConvertedChat>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub held: bool,
    #[serde(default, skip_serializing_if = "Carrying::is_default")]
    pub carrying: Carrying,
    /// The agent whose work carries on in the chat, which the hand-off
    /// records before the removal forgets the executions that report its
    /// session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leaving: Option<Box<Leaving>>,
}

/// Runs once the turn of the agent `execution` runs ends. A stop that keeps
/// that agent down until `shoal resume` `held` it: `taking` then waits
/// stopped too.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ToAgent {
    pub execution: ExecutionId,
    pub taking: Box<Taking>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub held: bool,
    /// Recorded by the hand-off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restart: Option<Box<Restart>>,
}

/// How the agent restarts once it was handed over: as the execution the
/// session it continues, or the agent tool that takes over, is saved
/// under, where it ran.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Restart {
    pub execution: ExecutionId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<Origin>,
}

impl Pending {
    /// Rather than leave it for `shoal resume`: true unless a stop held it or
    /// the new workspace's post-setup hook failed.
    pub fn restarts_agent(&self) -> bool {
        match self {
            Self::Workspace(to) => to.hook_failure.is_none() && !to.held,
            Self::Chat(ToChat { held, .. }) | Self::Agent(ToAgent { held, .. }) => !held,
        }
    }

    /// The kind of its operation.
    pub fn kind(&self) -> SpaceOperationKind {
        match self {
            Self::Workspace(_) => SpaceOperationKind::ToWorkspace,
            Self::Chat(_) => SpaceOperationKind::ToChat,
            Self::Agent(_) => SpaceOperationKind::ToAgent,
        }
    }
}

impl<'de> Deserialize<'de> for Pending {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        // Decoded as the fields it has tell its kind apart, so that a
        // failure names what the record lacks rather than that no kind
        // matched: only a workspace's names its mode, and only an agent's
        // whom it takes.
        let record = serde_json::Value::deserialize(deserializer)?;
        let decoded = if record.get("mode").is_some() {
            serde_json::from_value(record).map(Self::Workspace)
        } else if record.get("taking").is_some() {
            serde_json::from_value(record).map(Self::Agent)
        } else {
            serde_json::from_value(record).map(Self::Chat)
        };
        decoded.map_err(D::Error::custom)
    }
}

/// A space's conversion as its operation records it: where it stands, what
/// it carries and whether a step of it runs.
#[derive(Debug, Clone)]
pub struct Conversion {
    pub id: OperationId,
    pub step: Step,
    pub pending: Pending,
    /// A step of it runs under a claim of this daemon run.
    pub claimed: bool,
}

impl Conversion {
    /// Refuses a state its kind lacks, and a record of another kind.
    fn read(operation: &SpaceOperationRecord) -> Result<Self> {
        let step = match operation.kind {
            SpaceOperationKind::ToWorkspace => Step::ToWorkspace(operation.state()?),
            SpaceOperationKind::ToChat => Step::ToChat(operation.state()?),
            SpaceOperationKind::ToAgent => Step::ToAgent(operation.state()?),
            SpaceOperationKind::Move
            | SpaceOperationKind::Preparation
            | SpaceOperationKind::Unmerge => {
                bail!("operation {} is no conversion", operation.id)
            }
        };
        let (id, kind) = (operation.id, operation.kind);
        let SpaceOperation::Conversion(pending) = operation.record.clone() else {
            bail!("the record of the {kind} operation {id} is no conversion's");
        };
        if pending.kind() != kind {
            bail!(
                "the record of the {kind} operation {id} is a {}'s",
                pending.kind()
            );
        }
        Ok(Self {
            id,
            step,
            pending,
            claimed: operation.claimed(),
        })
    }
}

/// Besides its mode: with the model asked of it, from a fork of its session,
/// or else as the agent tool `taking` names takes its work over.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct Carrying {
    #[serde(default, skip_serializing_if = "crate::agent::ModelChoice::is_empty")]
    pub model: crate::agent::ModelChoice,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub taking: Option<Box<Taking>>,
}

impl Carrying {
    fn is_default(&self) -> bool {
        self.model.is_empty() && self.taking.is_none()
    }
}

/// Its agent, the execution it ran as, whose session it carries on, the
/// place it ran in, its mode and the permissions given to it.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ConvertedChat {
    pub agent: Agent,
    pub execution: ExecutionId,
    pub origin: Option<Origin>,
    pub mode: ModeName,
    pub narrowing: PermissionsConfig,
}

/// Records the conversion of the space `id` in its first step, refusing a
/// space that converts already.
pub fn record(tx: &Write<'_>, id: &SpaceId, pending: &Pending) -> Result<OperationId> {
    shoal_protocol::target_checks::conversion::require_available(
        "the space",
        conversion(&tx.state(), id)?.is_some(),
    )?;
    let step = Step::first(pending);
    let record = SpaceOperation::Conversion(pending.clone());
    Ok(SpaceOperations::start(tx, id, pending.kind(), step, record))
}

/// The space's conversion, while it runs.
pub fn conversion(state: &State, id: &SpaceId) -> Result<Option<Conversion>> {
    let found = operation_kinds::of_subject::<SpaceOperations>(state, id).into_iter();
    let mut converting = found.filter(|operation| operation.kind.converts());
    converting.next().map(Conversion::read).transpose()
}

/// One whose agent has yet to start in the new place.
pub fn pending(state: &State, id: &SpaceId) -> Result<Option<Pending>> {
    Ok(conversion(state, id)?.map(|conversion| conversion.pending))
}

/// The spaces that convert, with their conversions, oldest first.
pub fn all_conversions(state: &State) -> Result<Vec<(SpaceId, Conversion)>> {
    (operation_kinds::all::<SpaceOperations>(state).into_iter())
        .filter(|operation| operation.kind.converts())
        .map(|operation| Ok((operation.subject.clone(), Conversion::read(operation)?)))
        .collect()
}

/// Each change of a conversion into a workspace, as its space.
pub fn converting_interest() -> Interest {
    Interest::all::<Converting>()
}

struct Converting;

impl Route for Converting {
    type Source = SpaceOperations;
    type Target = SpaceKind;

    fn affected(before: &State, after: &State, key: &Key) -> Vec<Key> {
        [before, after]
            .into_iter()
            .filter_map(|state| state.get::<SpaceOperations>(key))
            .filter(|operation| operation.kind == SpaceOperationKind::ToWorkspace)
            .map(|operation| Key::new(operation.subject.as_str()))
            .collect()
    }
}

/// The chats that became workspaces, until each one's agent is handed
/// over there.
pub fn converting_to_workspaces(state: &State) -> Vec<SpaceId> {
    let kind = SpaceOperationKind::ToWorkspace;
    (operation_kinds::of_kind::<SpaceOperations>(state, kind).into_iter())
        .map(|operation| operation.subject.clone())
        .collect()
}

/// Decides how `event` changes the space's conversion and records what the
/// decision changed, returning the decision, or none without a
/// conversion.
pub fn change(tx: &Write<'_>, id: &SpaceId, event: &Event<'_>) -> Result<Option<Decision>> {
    let Some(conversion) = conversion(&tx.state(), id)? else {
        return Ok(None);
    };
    let decision = super::decide::decide(&conversion.step, &conversion.pending, event);
    apply(tx, &conversion, &decision)?;
    Ok(Some(decision))
}

/// Records what `decision` changed of `conversion`.
pub fn apply(tx: &Write<'_>, conversion: &Conversion, decision: &Decision) -> Result<()> {
    let id = conversion.id;
    match decision.next {
        Next::Finish => {
            SpaceOperations::finish(tx, id);
            return Ok(());
        }
        Next::Stay => {}
        Next::Move(to) => transition(tx, id, conversion.step, to)?,
    }
    match &decision.record {
        Some(record) => {
            let record = SpaceOperation::Conversion(record.clone());
            SpaceOperations::rewrite(tx, id, record)
        }
        None => Ok(()),
    }
}

/// Moves the operation `id` from `from` to `to`, which its decision,
/// read and recorded in one transaction, chose.
fn transition(tx: &Write<'_>, id: OperationId, from: Step, to: Step) -> Result<()> {
    let moved = match (from, to) {
        (Step::ToWorkspace(from), Step::ToWorkspace(to)) => {
            ToWorkspaceSteps::transition(tx, &id, &[from], to)? == Transition::Moved
        }
        (Step::ToChat(from), Step::ToChat(to)) => {
            ToChatSteps::transition(tx, &id, &[from], to)? == Transition::Moved
        }
        (Step::ToAgent(from), Step::ToAgent(to)) => {
            ToAgentSteps::transition(tx, &id, &[from], to)? == Transition::Moved
        }
        (from, to) => bail!("a conversion never moves from {from:?} to {to:?}"),
    };
    ensure!(
        moved,
        "conversion {id} changed while its decision was recorded"
    );
    Ok(())
}

/// Records that `claim` carries out the step `event` starts, as its
/// decision moves the conversion there, returning the conversion with what
/// it now holds. None when the decision starts another step than
/// `expected`, which its caller checked was due, or none, or without a
/// conversion.
pub fn begin_step(
    tx: &Write<'_>,
    id: &SpaceId,
    (event, expected): (&Event<'_>, Effect),
    claim: shoal_daemon_base::claims::ClaimId,
) -> Result<Option<Conversion>> {
    let Some(conversion) = conversion(&tx.state(), id)? else {
        return Ok(None);
    };
    let decision = super::decide::decide(&conversion.step, &conversion.pending, event);
    let Next::Move(step) = decision.next else {
        return Ok(None);
    };
    if decision.effect != Some(expected) {
        return Ok(None);
    }
    apply(tx, &conversion, &decision)?;
    SpaceOperations::claim(tx, conversion.id, claim.into())?;
    Ok(Some(Conversion {
        step,
        pending: decision.record.unwrap_or(conversion.pending),
        claimed: true,
        ..conversion
    }))
}

/// The agent's restart in the workspace waits for its end.
pub fn record_preparation(tx: &Write<'_>, id: &SpaceId, operation: &str) -> Result<FollowUps> {
    change(tx, id, &Event::PreparationStarted(operation))?;
    Ok(waits_for_turn())
}

/// The relocation waits for the agent's turn to end, which it may have
/// already.
fn waits_for_turn() -> FollowUps {
    FollowUps::wake(Wake::Agents)
}

/// Records why its post-setup hook failed, when it did. An end reported
/// before the conversion recorded its preparation, which starts first,
/// records that preparation too.
pub fn record_prepared(
    tx: &Write<'_>,
    id: &SpaceId,
    operation: &str,
    hook_failure: Option<&str>,
) -> Result<()> {
    let ended = Event::PreparationEnded {
        operation,
        hook_failure,
    };
    change(tx, id, &ended).map(drop)
}

/// The agent that carries on stays stopped once the conversion is made.
pub fn hold(tx: &Write<'_>, id: &SpaceId) -> Result<()> {
    change(tx, id, &Event::Held).map(drop)
}

pub fn record_chat_restart(tx: &Write<'_>, id: &SpaceId, execution: &ExecutionId) -> Result<()> {
    let restore_queued = shoal_store::agent_queue::of_execution(&tx.state(), execution).is_some();
    change(tx, id, &Event::WorkspaceReplaced { restore_queued }).map(drop)
}

pub fn handed_over(tx: &Write<'_>, id: &SpaceId, restart: Option<&Restart>) -> Result<()> {
    change(tx, id, &Event::HandedOver(restart)).map(drop)
}

/// The agent whose work carries on in the chat a workspace becomes.
pub fn record_leaving(tx: &Write<'_>, id: &SpaceId, leaving: Option<&Leaving>) -> Result<()> {
    change(tx, id, &Event::Leaving(leaving)).map(drop)
}

/// Runs once its agent restarted in the new place, or it failed for good.
pub fn forget(tx: &Write<'_>, id: &SpaceId) -> Result<()> {
    if let Some(conversion) = conversion(&tx.state(), id)? {
        SpaceOperations::finish(tx, conversion.id);
    }
    Ok(())
}

/// Records only while the workspace is ready and the agent's execution
/// runs, as a stop, which first reserves the workspace, has not ended it.
/// A `held` conversion, which leaves the chat stopped, records only while
/// no agent runs.
pub fn record_chat_conversion(
    tx: &Write<'_>,
    id: &SpaceId,
    chat: ConvertedChat,
    held: bool,
) -> Result<FollowUps> {
    let state = tx.state();
    let ready = crate::store::lifecycle::in_state(&state, id, crate::state::WorkspaceState::Ready);
    anyhow::ensure!(
        ready,
        "the workspace is no longer ready; it keeps its worktree"
    );
    let running = crate::executions::execution_state(&state, &chat.execution)
        == Some((id.to_owned(), crate::state::ExecutionState::Running));
    match held {
        true => anyhow::ensure!(
            !running,
            "the workspace's agent started meanwhile; remove its worktree again"
        ),
        false => anyhow::ensure!(
            running,
            "the workspace's agent was stopped meanwhile; remove its worktree again"
        ),
    }
    let pending = Pending::Chat(ToChat {
        chat: Box::new(chat),
        held,
        carrying: Carrying::default(),
        leaving: None,
    });
    record(tx, id, &pending)?;
    Ok(waits_for_turn())
}

/// Records only while that agent's execution runs.
pub fn record_agent_switch(
    tx: &Write<'_>,
    id: &SpaceId,
    execution: ExecutionId,
    taking: Taking,
) -> Result<FollowUps> {
    let running = crate::executions::execution_state(&tx.state(), &execution)
        == Some((id.to_owned(), crate::state::ExecutionState::Running));
    ensure!(running, "the agent was stopped meanwhile; convert it again");
    let pending = Pending::Agent(ToAgent {
        execution,
        taking: Box::new(taking),
        held: false,
        restart: None,
    });
    record(tx, id, &pending)?;
    Ok(waits_for_turn())
}

/// No agent starts there until the space's sessions are copied.
pub fn record_stopped_switch(
    tx: &Write<'_>,
    id: &SpaceId,
    execution: ExecutionId,
    taking: Taking,
) -> Result<()> {
    let pending = Pending::Agent(ToAgent {
        execution,
        taking: Box::new(taking),
        held: false,
        restart: None,
    });
    record(tx, id, &pending).map(drop)
}

#[cfg(test)]
pub(crate) mod tests;
