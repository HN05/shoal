use anyhow::{Result, bail, ensure};
use schemars::JsonSchema;
use serde::de::{Deserializer, Error as _};
use serde::{Deserialize, Serialize};
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_store::operation_kinds;
use shoal_store::operations::OperationId;
use shoal_store::space_records::SpaceKind;
use shoal_store::transitions::Transition;
use shoal_store::watches::{Interest, Route};
use shoal_store::{Key, State, Write};

use super::decide::{Decision, Effect, Event, Next};
use super::handoff::Taking;
use super::record::ChatRow;
use super::steps::{Step, ToAgentSteps, ToChatSteps, ToDirectorySteps, ToWorkspaceSteps};
use crate::daemon::Restarting;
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

#[derive(Debug, Clone, Serialize, JsonSchema)]
#[serde(untagged)]
pub enum Pending {
    Workspace(ToWorkspace),
    Chat(ToChat),
    Agent(ToAgent),
    Directory(ToDirectory),
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ToWorkspace {
    pub mode: ModeName,
    pub chat: Box<ChatRow>,
    pub execution: ExecutionId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preparation: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hook_failure: Option<String>,
    /// A stop that keeps the agent down until `shoal resume` held it, as when a
    /// move's step kept the stop from handing it over: the hand-over then
    /// leaves it stopped.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub held: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restart: Option<Box<Restart>>,
}

/// The agent's details outlive its execution, as when the agent exits first.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ToChat {
    pub chat: Box<ConvertedChat>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub held: bool,
    /// The hand-off records it before the removal forgets the executions that
    /// report its session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leaving: Option<Box<Leaving>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ToAgent {
    pub execution: ExecutionId,
    pub taking: Box<Taking>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub held: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restart: Option<Box<Restart>>,
}

/// The space's move into another worktree it has access to, or without one
/// into its repository's checkout, which its agent follows from a fork of its
/// session.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ToDirectory {
    pub execution: ExecutionId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<WorktreeId>,
    /// The worktree the space leaves and releases.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub releasing: Option<WorktreeId>,
    /// The mode the space takes there, as a worker returning to its
    /// restored worktree takes its mode back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<ModeName>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub held: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restart: Option<Box<Restart>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Restart {
    pub execution: ExecutionId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<Origin>,
}

impl ToDirectory {
    /// The move of the space whose agent ran as `execution` into `worktree`,
    /// or without one into its repository's checkout.
    pub fn new(execution: ExecutionId, worktree: Option<WorktreeId>) -> Self {
        Self {
            execution,
            worktree,
            releasing: None,
            mode: None,
            held: false,
            restart: None,
        }
    }
}

impl Pending {
    pub fn restarts_agent(&self) -> bool {
        let hook_failed = matches!(self, Self::Workspace(to) if to.hook_failure.is_some());
        !hook_failed && !self.held()
    }

    pub fn restart(&self) -> Option<&Restart> {
        match self {
            Self::Workspace(ToWorkspace { restart, .. })
            | Self::Agent(ToAgent { restart, .. })
            | Self::Directory(ToDirectory { restart, .. }) => restart.as_deref(),
            Self::Chat(_) => None,
        }
    }

    /// The execution whose agent the conversion carries on.
    fn carries_on(&self) -> Option<&ExecutionId> {
        match self {
            Self::Chat(ToChat { chat, .. }) => Some(&chat.execution),
            _ => self.restart().map(|restart| &restart.execution),
        }
    }

    pub(crate) fn held(&self) -> bool {
        match self {
            Self::Workspace(ToWorkspace { held, .. })
            | Self::Chat(ToChat { held, .. })
            | Self::Agent(ToAgent { held, .. })
            | Self::Directory(ToDirectory { held, .. }) => *held,
        }
    }

    pub fn kind(&self) -> SpaceOperationKind {
        match self {
            Self::Workspace(_) => SpaceOperationKind::ToWorkspace,
            Self::Chat(_) => SpaceOperationKind::ToChat,
            Self::Agent(_) => SpaceOperationKind::ToAgent,
            Self::Directory(_) => SpaceOperationKind::ToDirectory,
        }
    }
}

impl<'de> Deserialize<'de> for Pending {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        // Decoded as the fields it has tell its kind apart, so that a
        // failure names what the record lacks rather than that no kind
        // matched: only an agent's names whom it takes, only a workspace's
        // and a chat's name the chat, and of those only a workspace's names
        // its mode.
        let record = serde_json::Value::deserialize(deserializer)?;
        let decoded = if record.get("taking").is_some() {
            serde_json::from_value(record).map(Self::Agent)
        } else if record.get("chat").is_none() {
            serde_json::from_value(record).map(Self::Directory)
        } else if record.get("mode").is_some() {
            serde_json::from_value(record).map(Self::Workspace)
        } else {
            serde_json::from_value(record).map(Self::Chat)
        };
        decoded.map_err(D::Error::custom)
    }
}

#[derive(Debug, Clone)]
pub struct Conversion {
    pub id: OperationId,
    pub step: Step,
    pub pending: Pending,
    pub claimed: bool,
}

impl Conversion {
    fn read(operation: &SpaceOperationRecord) -> Result<Self> {
        let step = match operation.kind {
            SpaceOperationKind::ToWorkspace => Step::ToWorkspace(operation.state()?),
            SpaceOperationKind::ToChat => Step::ToChat(operation.state()?),
            SpaceOperationKind::ToAgent => Step::ToAgent(operation.state()?),
            SpaceOperationKind::ToDirectory => Step::ToDirectory(operation.state()?),
            SpaceOperationKind::Move
            | SpaceOperationKind::Preparation
            | SpaceOperationKind::Merge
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

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ConvertedChat {
    pub agent: Agent,
    pub execution: ExecutionId,
    pub origin: Option<Origin>,
    pub mode: ModeName,
    pub narrowing: PermissionsConfig,
}

pub fn record(tx: &Write<'_>, id: &SpaceId, pending: &Pending) -> Result<OperationId> {
    shoal_protocol::target_checks::conversion::require_available(
        "the space",
        conversion(&tx.state(), id)?.is_some(),
    )?;
    let step = Step::first(pending);
    let record = SpaceOperation::Conversion(pending.clone());
    Ok(SpaceOperations::start(tx, id, pending.kind(), step, record))
}

pub fn conversion(state: &State, id: &SpaceId) -> Result<Option<Conversion>> {
    let found = operation_kinds::of_subject::<SpaceOperations>(state, id).into_iter();
    let mut converting = found.filter(|operation| operation.kind.converts());
    converting.next().map(Conversion::read).transpose()
}

pub fn pending(state: &State, id: &SpaceId) -> Result<Option<Pending>> {
    Ok(conversion(state, id)?.map(|conversion| conversion.pending))
}

/// Whether the conversion `restarting` names still restarts the agent of the
/// space `id` from the execution it names, which a stop that held the agent
/// keeps it from.
pub fn restarts(state: &State, id: &SpaceId, restarting: &Restarting) -> Result<bool> {
    Ok(conversion(state, id)?.is_some_and(|conversion| {
        conversion.id == restarting.conversion
            && conversion.step.restarts()
            && conversion.pending.restarts_agent()
            && conversion.pending.carries_on() == Some(&restarting.execution)
    }))
}

pub fn all_conversions(state: &State) -> Result<Vec<(SpaceId, Conversion)>> {
    (operation_kinds::all::<SpaceOperations>(state).into_iter())
        .filter(|operation| operation.kind.converts())
        .map(|operation| Ok((operation.subject.clone(), Conversion::read(operation)?)))
        .collect()
}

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

/// Whether the space `id` hands its agent over to another one.
pub fn switching_agent(state: &State, id: &SpaceId) -> bool {
    let kind = SpaceOperationKind::ToAgent;
    (operation_kinds::of_kind::<SpaceOperations>(state, kind).into_iter())
        .any(|operation| operation.subject == *id)
}

pub fn converting_to_workspaces(state: &State) -> Vec<SpaceId> {
    let kind = SpaceOperationKind::ToWorkspace;
    (operation_kinds::of_kind::<SpaceOperations>(state, kind).into_iter())
        .map(|operation| operation.subject.clone())
        .collect()
}

pub fn change(tx: &Write<'_>, id: &SpaceId, event: &Event<'_>) -> Result<Option<Decision>> {
    let Some(conversion) = conversion(&tx.state(), id)? else {
        return Ok(None);
    };
    let decision = super::decide::decide(&conversion.step, &conversion.pending, event);
    apply(tx, &conversion, &decision)?;
    Ok(Some(decision))
}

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
        (Step::ToDirectory(from), Step::ToDirectory(to)) => {
            ToDirectorySteps::transition(tx, &id, &[from], to)? == Transition::Moved
        }
        (from, to) => bail!("a conversion never moves from {from:?} to {to:?}"),
    };
    ensure!(
        moved,
        "conversion {id} changed while its decision was recorded"
    );
    Ok(())
}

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

pub fn record_preparation(tx: &Write<'_>, id: &SpaceId, operation: &str) -> Result<FollowUps> {
    change(tx, id, &Event::PreparationStarted(operation))?;
    Ok(waits_for_turn())
}

fn waits_for_turn() -> FollowUps {
    FollowUps::wake(Wake::Agents)
}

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

pub fn record_leaving(tx: &Write<'_>, id: &SpaceId, leaving: Option<&Leaving>) -> Result<()> {
    change(tx, id, &Event::Leaving(leaving)).map(drop)
}

pub fn forget(tx: &Write<'_>, id: &SpaceId) -> Result<()> {
    if let Some(conversion) = conversion(&tx.state(), id)? {
        SpaceOperations::finish(tx, conversion.id);
    }
    Ok(())
}

/// Records only while the workspace is ready and the agent's execution runs, as
/// a stop, which first reserves the workspace, has not ended it. A `held`
/// conversion, which leaves the chat stopped, records only while no agent runs.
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
        leaving: None,
    });
    record(tx, id, &pending)?;
    Ok(waits_for_turn())
}

pub fn record_agent_switch(
    tx: &Write<'_>,
    id: &SpaceId,
    execution: ExecutionId,
    taking: Taking,
) -> Result<(OperationId, FollowUps)> {
    ensure_runs(tx, id, &execution, "convert it again")?;
    record_switch(tx, id, execution, taking)
}

/// No agent starts there until the space's sessions are copied.
pub fn record_stopped_switch(
    tx: &Write<'_>,
    id: &SpaceId,
    execution: ExecutionId,
    taking: Taking,
) -> Result<(OperationId, FollowUps)> {
    record_switch(tx, id, execution, taking)
}

fn record_switch(
    tx: &Write<'_>,
    id: &SpaceId,
    execution: ExecutionId,
    taking: Taking,
) -> Result<(OperationId, FollowUps)> {
    let pending = Pending::Agent(ToAgent {
        execution,
        taking: Box::new(taking),
        held: false,
        restart: None,
    });
    let conversion = record(tx, id, &pending)?;
    Ok((conversion, waits_for_turn()))
}

/// Records only while the agent's execution runs, so its turn's end moves it.
pub fn record_directory_change(tx: &Write<'_>, id: &SpaceId, to: ToDirectory) -> Result<FollowUps> {
    ensure_runs(tx, id, &to.execution, "run the command again")?;
    record(tx, id, &Pending::Directory(to))?;
    Ok(waits_for_turn())
}

/// No agent starts there until its saved session is forked into the new
/// directory, and it stays stopped after.
pub fn record_stopped_directory_change(
    tx: &Write<'_>,
    id: &SpaceId,
    to: ToDirectory,
) -> Result<()> {
    record(
        tx,
        id,
        &Pending::Directory(ToDirectory { held: true, ..to }),
    )
    .map(drop)
}

fn ensure_runs(tx: &Write<'_>, id: &SpaceId, execution: &ExecutionId, retry: &str) -> Result<()> {
    let running = crate::executions::execution_state(&tx.state(), execution)
        == Some((id.to_owned(), crate::state::ExecutionState::Running));
    ensure!(running, "the agent was stopped meanwhile; {retry}");
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests;
