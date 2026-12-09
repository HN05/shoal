//! What each request requires of the space it acts on. The daemon runs the
//! check before the request's handler, and a handler that reads the space
//! again under a lock judges it by the same check, so both refuse alike.
use shoal_selectors::Selector;
use std::collections::HashSet;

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
    /// Preparing, ready or failed, with no execution in it but the caller's
    /// own.
    SetupWorkspace,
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
    /// A ready workspace or a chat that recorded its completion.
    DoneSpace,
    HeldSpace,
    MarkedSpace,
    StackedWorkspace,
    /// A space whose agent session this machine's terminal hosts keep.
    SessionSpace,
    /// A space whose agent's directory this machine has, for a shell or an
    /// app to enter.
    DirectorySpace,
}

/// What a check reads besides the space. [`crate::Spaces::facts`] loads only what
/// the check reads.
#[derive(Debug, Default)]
pub struct Facts {
    /// The spaces where work other than the caller's own execution runs,
    /// which a setup must leave running.
    pub busy: HashSet<SpaceId>,
    pub sessions: HashSet<SpaceId>,
    pub directories: HashSet<SpaceId>,
}

#[derive(Debug)]
pub enum Verdict {
    Accepted,
    /// Refused for a reason worth showing, such as its state.
    Refused(anyhow::Error),
    /// It lacks what the request acts on, such as a worktree or a running
    /// agent to stop. The request is refused with the error where there is
    /// one; otherwise its handler says what becomes of it.
    Lacking(Option<anyhow::Error>),
}

impl Verdict {
    pub fn require(self) -> Result<()> {
        match self {
            Self::Accepted | Self::Lacking(None) => Ok(()),
            Self::Refused(error) | Self::Lacking(Some(error)) => Err(error),
        }
    }
}

impl TargetCheck {
    /// Whether the request path reads the space to judge it: only a check
    /// that can refuse what the handler would not refuse first. Every
    /// recorded space passes `Space`. A workspace check refuses only a chat,
    /// which `Spaces::workspace` refuses alike. A check of what a space has
    /// only leaves out one without it, which its handler answers.
    pub(crate) fn refuses_before_handler(self) -> bool {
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
            | Self::SetupWorkspace
            | Self::SettledWorkspace
            | Self::SettledSpace
            | Self::LinkingSpace
            | Self::LinkingWorkspace
            | Self::CheckpointedWorkspace
            | Self::DoneSpace => true,
        }
    }

    /// Whether the request acts on a task's space, which has neither a
    /// worktree nor an agent. Only a request that reads a space does.
    pub fn takes_task(check: Option<Self>) -> bool {
        check == Some(Self::AnySpace)
    }

    pub fn judge(self, space: &Space, facts: &Facts) -> Verdict {
        if let Some(task) = space.task().filter(|_| !Self::takes_task(Some(self))) {
            return Verdict::Lacking(Some(task.refusal(space.number)));
        }
        match self {
            Self::AnySpace | Self::Space => Verdict::Accepted,
            Self::Workspace => workspace(space, |_| Verdict::Accepted),
            Self::ReadyWorkspace => workspace(space, |w| ready(space, w.state)),
            Self::ReadySpace => ready_space(space),
            Self::AwaitedReadySpace => awaited_ready(space),
            Self::SetupWorkspace => setup(space, facts.busy.contains(&space.id)),
            Self::SettledWorkspace => workspace(space, |w| settled(space, w.state)),
            Self::SettledSpace => settled_space(space),
            Self::LinkingSpace => linking_space(space),
            Self::LinkingWorkspace => workspace(space, |w| linking(w.state)),
            Self::CheckpointedWorkspace => workspace(space, |w| checkpointed(w.state)),
            Self::RunningSpace => present(space.space_state.live()),
            Self::DoneSpace => done_space(space),
            Self::HeldSpace => present(!space.holds.is_empty()),
            Self::MarkedSpace => present(!space.review.is_empty()),
            Self::StackedWorkspace => workspace(space, |w| present(w.base_workspace.is_some())),
            Self::SessionSpace => present(facts.sessions.contains(&space.id)),
            Self::DirectorySpace => present(facts.directories.contains(&space.id)),
        }
    }
}

/// A space without a worktree lacks it and is refused as
/// [`crate::Spaces::workspace`] refuses it.
fn workspace(space: &Space, judged: impl FnOnce(&Worktree) -> Verdict) -> Verdict {
    match &space.worktree() {
        Some(worktree) => judged(worktree),
        None => Verdict::Lacking(Some(no_worktree(space))),
    }
}

/// A handler that read the state again under a lock asks this too.
pub fn ready<P: RepositoryPart>(workspace: &Space<P>, state: WorkspaceState) -> Verdict {
    match state {
        WorkspaceState::Ready => Verdict::Accepted,
        state => Verdict::Refused(not_ready(workspace, state)),
    }
}

/// Also accepts a failed workspace whose interrupted operation the request
/// finishes. A handler that read the state again under a lock asks this too.
pub fn settled<P: RepositoryPart>(workspace: &Space<P>, state: WorkspaceState) -> Verdict {
    match state {
        WorkspaceState::Ready | WorkspaceState::Failed => Verdict::Accepted,
        state => Verdict::Refused(not_ready(workspace, state)),
    }
}

/// Worded as the store's recheck in a transaction words it.
fn not_ready<P: RepositoryPart>(workspace: &Space<P>, state: WorkspaceState) -> anyhow::Error {
    shoal_store::not_ready(workspace.number, &workspace.id, &workspace.name, state)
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
        Some(worktree) if worktree.state.passes() => Verdict::Accepted,
        Some(worktree) => ready(space, worktree.state),
        None => Verdict::Accepted,
    }
}

fn setup(space: &Space, busy: bool) -> Verdict {
    workspace(space, |worktree| match worktree.state {
        WorkspaceState::Preparing | WorkspaceState::Ready | WorkspaceState::Failed if busy => {
            let number = space.number;
            Verdict::Refused(anyhow::anyhow!(
                "workspace {space} runs work; setup runs once it ends, which shoal stop {number} does",
                number = Selector::from(number)
            ))
        }
        WorkspaceState::Preparing | WorkspaceState::Ready | WorkspaceState::Failed => {
            Verdict::Accepted
        }
        state => Verdict::Refused(not_ready(space, state)),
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
        false => Verdict::Refused(anyhow::anyhow!(
            "workspace cannot change links while {state}"
        )),
    }
}

/// Ready, stopping or failed: no other lifecycle operation holds the
/// workspace then.
pub fn checkpointed(state: WorkspaceState) -> Verdict {
    match state {
        WorkspaceState::Ready | WorkspaceState::Stopping | WorkspaceState::Failed => {
            Verdict::Accepted
        }
        state => Verdict::Refused(anyhow::anyhow!(
            "workspace is {state}; take a checkpoint once that operation finishes"
        )),
    }
}

/// Only a ready workspace or a chat withdraws its completion.
fn done_space(space: &Space) -> Verdict {
    match space.done() {
        true => ready_space(space),
        false => Verdict::Lacking(None),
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

#[cfg(test)]
mod tests;
