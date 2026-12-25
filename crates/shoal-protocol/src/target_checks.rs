pub mod cleanup;
pub mod conversion;
pub use conversion::Conversion;
pub mod lifecycle;
pub use lifecycle::LifecycleEvent;
mod agents;
pub use agents::{AgentEvent, bulk_stop, idle_turn, restartable, resume};
mod completion;
use crate::space_names::SpaceName;
pub use completion::CompletionEvent;
use shoal_ids::space_ids::SpaceNumber;
use shoal_selectors::Selector;

use anyhow::Result;
use shoal_ids::space_ids::SpaceId;

use crate::{
    model::{RepositoryPart, Space, Worktree},
    refusal::{Reason, Refusal},
    state::WorkspaceState,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetCheck {
    /// Any space, a task's too, for a request that only reads it.
    AnySpace,
    /// Any workspace or chat, running or stopped.
    Space,
    Workspace,
    ReadyWorkspace,
    ReadySpace,
    /// A ready workspace, or one in a lifecycle operation that passes, which
    /// the request waits out; or a chat.
    AwaitedReadySpace,
    /// Where a claimed CI job's runner starts: its workspace, judged as
    /// `AwaitedReadySpace`, or the task space it runs in.
    JobSpace,
    /// Preparing, ready or failed, with no execution in it but the caller's
    /// own.
    SetupWorkspace,
    /// As `SetupWorkspace`, or with a setup under way that the request
    /// follows instead of running its own.
    PreparedWorkspace,
    /// A ready workspace, or a failed one an interrupted operation left for
    /// the request to finish.
    SettledWorkspace,
    /// A ready or failed workspace, one whose preparation waits with
    /// nothing started in it, or a chat.
    SettledSpace,
    /// A workspace that takes link changes, or a chat.
    LinkingSpace,
    /// A workspace that takes link changes.
    LinkingWorkspace,
    /// Ready, stopping or failed.
    CheckpointedWorkspace,
    /// A space where an agent or command runs. The request acts on nothing
    /// in another.
    RunningSpace,
    Completion(CompletionEvent),
    Agent(AgentEvent),
    Convert(Conversion),
    Lifecycle(LifecycleEvent),
    HeldSpace,
    MarkedSpace,
    StackedWorkspace,
    /// A space whose agent session this machine's terminal hosts keep.
    SessionSpace,
    /// A space whose agent's directory this machine has, for a shell or an
    /// app to enter.
    DirectorySpace,
}

#[derive(Debug)]
pub enum Observation {
    OtherExecutions,
    Session,
    Directory,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StateReason {
    NotReady(WorkspaceState),
    Moving,
    Preparing,
    Busy,
    LinkChange(WorkspaceState),
    Checkpoint(WorkspaceState),
    Unfinished,
    Converting,
    NoRepository,
    UserHold,
    Stacked,
}

#[derive(Debug)]
pub enum Verdict {
    Wait(WorkspaceState),
    CheckEffects,
    Needs(Observation),
    Accepted,
    /// Refused for a reason worth showing, such as its state.
    Refused(StateReason, anyhow::Error),
    /// It lacks what the request acts on, such as a worktree or a running
    /// agent to stop. The request is refused with the error where there is
    /// one; otherwise its handler says what becomes of it.
    Lacking(Option<anyhow::Error>),
}

impl Verdict {
    pub fn require(self) -> Result<()> {
        match self {
            Self::Needs(what) => anyhow::bail!("missing observation: {what:?}"),
            Self::CheckEffects | Self::Wait(_) | Self::Accepted | Self::Lacking(None) => Ok(()),
            Self::Refused(_, error) | Self::Lacking(Some(error)) => Err(error),
        }
    }
}

impl TargetCheck {
    /// Whether the request path reads the space to judge it: only a check
    /// that can refuse what the handler would not refuse first. Every
    /// recorded space passes `Space`. A workspace check refuses only a chat,
    /// which `Spaces::workspace` refuses alike. A check of what a space has
    /// only leaves out one without it, which its handler answers.
    pub fn refuses_before_handler(self) -> bool {
        match self {
            Self::AnySpace
            | Self::Space
            | Self::Workspace
            | Self::RunningSpace
            | Self::HeldSpace
            | Self::MarkedSpace
            | Self::StackedWorkspace
            | Self::SessionSpace
            | Self::DirectorySpace => false,
            Self::ReadyWorkspace
            | Self::ReadySpace
            | Self::AwaitedReadySpace
            | Self::JobSpace
            | Self::SetupWorkspace
            | Self::PreparedWorkspace
            | Self::SettledWorkspace
            | Self::SettledSpace
            | Self::LinkingSpace
            | Self::LinkingWorkspace
            | Self::CheckpointedWorkspace
            | Self::Lifecycle(_)
            | Self::Convert(_)
            | Self::Agent(_)
            | Self::Completion(_) => true,
        }
    }

    /// Whether the request acts on a task's space, which has neither a
    /// worktree nor an agent. Only a request that reads a space does.
    pub fn takes_task(check: Option<Self>) -> bool {
        check == Some(Self::AnySpace)
    }

    /// Whether the request acts on the task space a claimed CI job runs
    /// in, as on a job's workspace: its runner's start, a stop and a
    /// removal do.
    pub fn reaches_running_job(check: Option<Self>) -> bool {
        matches!(
            check,
            Some(
                Self::JobSpace
                    | Self::Lifecycle(LifecycleEvent::Remove)
                    | Self::Agent(AgentEvent::Stop)
            )
        )
    }

    pub fn judge(self, space: &Space) -> Verdict {
        if let Some(task) = space.task().filter(|_| !Self::takes_task(Some(self))) {
            return Verdict::Lacking(Some(task.refusal(space.number)));
        }
        if matches!(
            self,
            Self::SetupWorkspace | Self::PreparedWorkspace | Self::SettledWorkspace
        ) && matches!(
            space.space_state.presence,
            crate::space_state::Presence::Moving { .. }
        ) {
            return moving(space);
        }
        match self {
            Self::AnySpace | Self::Space => Verdict::Accepted,
            Self::Workspace => workspace(space, |_| Verdict::Accepted),
            Self::ReadyWorkspace => workspace(space, |w| ready(space, w.state)),
            Self::ReadySpace => ready_space(space),
            Self::AwaitedReadySpace | Self::JobSpace => awaited_ready(space),
            Self::SetupWorkspace | Self::PreparedWorkspace => setup(space),
            Self::SettledWorkspace => workspace(space, |w| settled(space, w.state)),
            Self::SettledSpace => settled_space(space),
            Self::LinkingSpace => linking_space(space),
            Self::LinkingWorkspace => workspace(space, |w| linking(w.state)),
            Self::CheckpointedWorkspace => workspace(space, |w| checkpointed(w.state)),
            Self::RunningSpace => present(space.space_state.live()),
            Self::Lifecycle(event) => event.judge(space),
            Self::Convert(event) => event.judge(space),
            Self::Agent(event) => event.judge(space),
            Self::Completion(event) => event.judge(space, &space.space_state),
            Self::HeldSpace => present(!space.holds.is_empty()),
            Self::MarkedSpace => present(!space.review.is_empty()),
            Self::StackedWorkspace => workspace(space, |w| present(w.base_worktree.is_some())),
            Self::SessionSpace => Verdict::Needs(Observation::Session),
            Self::DirectorySpace => Verdict::Needs(Observation::Directory),
        }
    }
}

/// A space without a worktree lacks it and is refused as
/// the workspace lookup refuses it.
fn workspace(space: &Space, judged: impl FnOnce(&Worktree) -> Verdict) -> Verdict {
    match &space.worktree() {
        Some(worktree) => judged(worktree),
        None => Verdict::Lacking(Some(no_worktree(space))),
    }
}

/// A handler that read the state again under a lock asks this too.
pub fn ready<P: RepositoryPart>(workspace: &Space<P>, state: WorkspaceState) -> Verdict {
    ready_record(workspace.number, &workspace.id, &workspace.name, state)
}

pub fn ready_record(
    number: SpaceNumber,
    id: &SpaceId,
    name: &SpaceName,
    state: WorkspaceState,
) -> Verdict {
    match state {
        WorkspaceState::Ready => Verdict::Accepted,
        state => Verdict::Refused(
            StateReason::NotReady(state),
            not_ready(number, id, name, state),
        ),
    }
}

/// Also accepts a failed workspace whose interrupted operation the request
/// finishes. A handler that read the state again under a lock asks this too.
pub fn settled<P: RepositoryPart>(workspace: &Space<P>, state: WorkspaceState) -> Verdict {
    match state {
        WorkspaceState::Ready | WorkspaceState::Failed => Verdict::Accepted,
        state => not_ready_verdict(workspace, state),
    }
}

fn moving(space: &Space) -> Verdict {
    Verdict::Refused(
        StateReason::Moving,
        anyhow::anyhow!("space {space} is moving"),
    )
}

fn not_ready_verdict<P: RepositoryPart>(workspace: &Space<P>, state: WorkspaceState) -> Verdict {
    Verdict::Refused(
        StateReason::NotReady(state),
        not_ready(workspace.number, &workspace.id, &workspace.name, state),
    )
}

fn settled_space(space: &Space) -> Verdict {
    match &space.worktree() {
        Some(worktree) if worktree.preparation_waits.is_some() => Verdict::Accepted,
        Some(worktree) => settled(space, worktree.state),
        None => Verdict::Accepted,
    }
}

fn ready_space(space: &Space) -> Verdict {
    match &space.worktree() {
        Some(worktree) => ready(space, worktree.state),
        None => Verdict::Accepted,
    }
}

fn awaited_ready(space: &Space) -> Verdict {
    match &space.worktree() {
        Some(worktree) if worktree.state.passes() => Verdict::Wait(worktree.state),
        Some(worktree) => ready(space, worktree.state),
        None => Verdict::Accepted,
    }
}

pub const SETUP_STATES: &[WorkspaceState] = &[
    WorkspaceState::Ready,
    WorkspaceState::Failed,
    WorkspaceState::Preparing,
];

pub fn setup_wait<P: RepositoryPart>(
    space: &Space<P>,
    wait: Option<&crate::model::PreparationWait>,
) -> Result<()> {
    match wait {
        None | Some(crate::model::PreparationWait::Stopped) => Ok(()),
        Some(waits) => anyhow::bail!(
            "{}; `shoal rm {}` removes the workspace",
            crate::model::PreparationHold::Waits(waits).refusal(&space.name, space.number),
            Selector::from(space.number)
        ),
    }
}

fn setup(space: &Space) -> Verdict {
    workspace(space, |worktree| match worktree.state {
        state if SETUP_STATES.contains(&state) => {
            match setup_wait(space, worktree.preparation_waits.as_ref()) {
                Ok(()) => Verdict::Needs(Observation::OtherExecutions),
                Err(error) => Verdict::Refused(StateReason::Preparing, error),
            }
        }
        state => not_ready_verdict(space, state),
    })
}

fn linking_space(space: &Space) -> Verdict {
    match &space.worktree() {
        Some(worktree) => linking(worktree.state),
        None => Verdict::Accepted,
    }
}

/// A link change asks this again in the transaction that records it.
pub fn linking(state: WorkspaceState) -> Verdict {
    match state.accepts_links() {
        true => Verdict::Accepted,
        false => Verdict::Refused(
            StateReason::LinkChange(state),
            anyhow::anyhow!("workspace cannot change links while {state}"),
        ),
    }
}

/// Ready, stopping or failed: no other lifecycle operation holds the
/// workspace then.
pub fn checkpointed(state: WorkspaceState) -> Verdict {
    match state {
        WorkspaceState::Ready | WorkspaceState::Stopping | WorkspaceState::Failed => {
            Verdict::Accepted
        }
        state => Verdict::Refused(
            StateReason::Checkpoint(state),
            anyhow::anyhow!("workspace is {state}; take a checkpoint once that operation finishes"),
        ),
    }
}

/// Leaves the handler to answer for a space without it.
fn present(has: bool) -> Verdict {
    match has {
        true => Verdict::Accepted,
        false => Verdict::Lacking(None),
    }
}

/// The refusal of `space`, which has no worktree, by a command that needs
/// one.
pub fn no_worktree(space: &Space) -> anyhow::Error {
    let message = format!("space {space} has no worktree; this command needs one");
    Refusal::new(Reason::NotFound, message).into()
}

pub fn not_ready(
    number: SpaceNumber,
    id: &SpaceId,
    name: &SpaceName,
    state: WorkspaceState,
) -> anyhow::Error {
    let number = Selector::from(number);
    let remedy = match state {
        WorkspaceState::Failed => {
            format!("shoal status {number} shows why, and shoal setup {number} retries its setup")
        }
        WorkspaceState::Preparing => format!(
            "run the command again once it is ready; shoal status {number} shows how far it got"
        ),
        WorkspaceState::Removing => format!("shoal restore {id} reopens it once it is removed"),
        WorkspaceState::Ready
        | WorkspaceState::Stopping
        | WorkspaceState::Reconciling
        | WorkspaceState::Restoring
        | WorkspaceState::Updating => {
            "run the command again once that operation finishes".to_owned()
        }
    };
    let message = format!("workspace {number} ({name}) is {state}; {remedy}");
    Refusal::new(Reason::NotReady, message).into()
}

#[cfg(test)]
mod tests;
