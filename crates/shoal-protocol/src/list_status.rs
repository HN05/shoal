//! The status lists show for a space or a queued agent.
use crate::{
    model::{QueueEntry, RepositoryPart, Space, Worktree},
    space_state::{AgentStage, Presence},
    state::{AgentState, QueueKind, QueueState, Sleep},
};

shoal_states::states! {
    /// What a list row shows a workspace, chat or queued agent doing; its
    /// value name is its label in kebab case. Lists sort spaces by it in
    /// declaration order: working agents first, then what needs the user,
    /// failures, changes under way, queued agents, and quiet spaces last.
    #[derive(PartialOrd, Ord)]
    ListStatus: ValueEnum {
        Working => "working",
        /// An agent or command without a reported turn state runs.
        ProcessRunning => "process-running",
        /// No agent of its own has started, and the agent above that does
        /// its work is working.
        ParentWorking => "parent-working",
        NeedsInput => "needs-input",
        Ready => "ready",
        Stopped => "stopped",
        Failed => "failed",
        Starting => "starting",
        Preparing => "preparing",
        Restoring => "restoring",
        Updating => "updating",
        Reconciling => "reconciling",
        Stopping => "stopping",
        Removing => "removing",
        /// A move to another machine carries it.
        Moving => "moving",
        Queued => "queued",
        /// Its progress records what blocks it.
        Blocked => "blocked",
        /// Its preparation waits for the blockers of the agent that opens
        /// it, before it creates the worktree.
        PreparationBlocked => "preparation-blocked",
        Waiting => "waiting",
        /// An agent Shoal stopped and brings back on its own, or an idle
        /// one `shoal sleep` put to sleep.
        Asleep => "asleep",
        Inactive => "inactive",
        Finished => "finished",
    }
}

impl ListStatus {
    /// What `space`'s state shows, with what its record adds: its ready
    /// marks, its sleep, and the turn of the coordinator that does its work.
    pub fn of<W: RepositoryPart>(space: &Space<W>) -> Self {
        match space.space_state.presence {
            Presence::Ready => Self::of_ready(space),
            Presence::Preparing if space.worktree().is_some_and(Worktree::waits_for_blockers) => {
                Self::PreparationBlocked
            }
            Presence::Preparing => Self::Preparing,
            Presence::Stopping => Self::Stopping,
            Presence::Updating => Self::Updating,
            Presence::Reconciling => Self::Reconciling,
            Presence::Restoring => Self::Restoring,
            Presence::Removing => Self::Removing,
            Presence::Failed => Self::Failed,
            Presence::Moving { .. } => Self::Moving,
        }
    }

    fn of_ready<W: RepositoryPart>(space: &Space<W>) -> Self {
        let state = &space.space_state;
        let work = &state.work;
        match &state.agent {
            AgentStage::Asleep { .. } => Self::Asleep,
            AgentStage::Stopped { .. } if work.done.is_some() => Self::Finished,
            AgentStage::Stopped { .. } if work.blocked => Self::Blocked,
            AgentStage::Stopped { .. } => Self::Stopped,
            AgentStage::Running { turn } => Self::of_turn(space, *turn),
            AgentStage::Restarting | AgentStage::Unknown => Self::of_turn(space, None),
            AgentStage::Queued { .. } => Self::Queued,
            AgentStage::Starting { .. } => Self::Starting,
            AgentStage::Failed => Self::Failed,
            AgentStage::None => Self::of_unattended(space),
        }
    }

    /// A space whose agent runs and last reported `turn`.
    fn of_turn<W: RepositoryPart>(space: &Space<W>, turn: Option<AgentState>) -> Self {
        let work = &space.space_state.work;
        match turn {
            Some(AgentState::Waiting) => Self::NeedsInput,
            _ if work.blocked => Self::Blocked,
            _ if work.done.is_some() => Self::Finished,
            _ if !space.review.is_empty() && marks_wait(turn) => Self::Ready,
            Some(state) => Self::sleeping(state, space.sleep),
            None => Self::ProcessRunning,
        }
    }

    /// A space without an agent of its own.
    fn of_unattended<W: RepositoryPart>(space: &Space<W>) -> Self {
        let state = &space.space_state;
        match () {
            _ if state.work.blocked => Self::Blocked,
            _ if state.work.done.is_some() => Self::Finished,
            _ if !space.review.is_empty() => Self::Ready,
            _ if state.runs_commands() => Self::ProcessRunning,
            _ if space.coordinator_state == Some(AgentState::Working) => Self::ParentWorking,
            _ => Self::Inactive,
        }
    }

    /// [`Self::of`], or while nothing Shoal started runs in the ready
    /// space, the status of `entry`, an agent queued to start there.
    pub fn of_listed<W: RepositoryPart>(space: &Space<W>, entry: Option<&QueueEntry>) -> Self {
        let state = &space.space_state;
        match entry {
            Some(entry) if state.presence == Presence::Ready && !state.runs() => {
                Self::of_entry(entry)
            }
            _ => Self::of(space),
        }
    }

    /// [`Self::of_listed`] with the first agent of `queued` that
    /// [`queued_in`] finds in `space`.
    pub fn of_queued<W: RepositoryPart>(space: &Space<W>, queued: &[QueueEntry]) -> Self {
        let entry = queued_in(space, queued).into_iter().next();
        Self::of_listed(space, entry)
    }

    pub fn of_entry(entry: &QueueEntry) -> Self {
        match entry.state {
            QueueState::Queued => Self::Queued,
            QueueState::Starting => Self::Starting,
            QueueState::Failed => Self::Failed,
        }
    }

    pub fn agent(state: AgentState) -> Self {
        match state {
            AgentState::Working => Self::Working,
            AgentState::Waiting => Self::NeedsInput,
            AgentState::Idle => Self::Waiting,
        }
    }

    /// The agent's turn `state`, an idle agent shown asleep while `sleep`
    /// lasts.
    pub fn sleeping(state: AgentState, sleep: Option<Sleep>) -> Self {
        match (state, sleep) {
            (AgentState::Idle, Some(_)) => Self::Asleep,
            (state, _) => Self::agent(state),
        }
    }

    /// An agent whose turn finished is waiting, for the user or for PR
    /// activity that wakes it; inactive means nothing runs.
    pub fn label(self) -> &'static str {
        match self {
            Self::Preparing => "preparing",
            Self::Stopping => "stopping",
            Self::Removing => "removing",
            Self::Moving => "moving",
            Self::Reconciling => "reconciling",
            Self::Restoring => "restoring",
            Self::Updating => "updating",
            Self::Failed => "failed",
            Self::Stopped => "stopped",
            Self::NeedsInput => "needs input",
            Self::Blocked => "blocked",
            Self::PreparationBlocked => "preparation blocked",
            Self::Finished => "finished",
            Self::Ready => "ready",
            Self::Working => "working",
            Self::Waiting => "waiting",
            Self::Asleep => "asleep",
            Self::ProcessRunning => "process running",
            Self::ParentWorking => "parent working",
            Self::Inactive => "inactive",
            Self::Queued => "queued",
            Self::Starting => "starting",
        }
    }

    /// What the status asks of the user, which its row marker shows.
    pub fn group(self) -> Group {
        match self {
            Self::NeedsInput | Self::Ready | Self::Stopped => Group::YourTurn,
            Self::Working | Self::ProcessRunning | Self::ParentWorking => Group::Busy,
            Self::Waiting
            | Self::Asleep
            | Self::Blocked
            | Self::PreparationBlocked
            | Self::Finished
            | Self::Inactive
            | Self::Queued => Group::Quiet,
            Self::Preparing
            | Self::Stopping
            | Self::Removing
            | Self::Moving
            | Self::Reconciling
            | Self::Restoring
            | Self::Updating
            | Self::Starting => Group::Changing,
            Self::Failed => Group::Failed,
        }
    }
}

/// The agents of `queued` waiting to start in `space`, in queue order,
/// except the restore that brings back its asleep agent, which its own
/// status shows.
pub fn queued_in<'a, W: RepositoryPart>(
    space: &Space<W>,
    queued: &'a [QueueEntry],
) -> Vec<&'a QueueEntry> {
    let asleep = |entry: &QueueEntry| {
        space.space_state.agent.asleep()
            && entry.kind == QueueKind::Restore
            && entry.state == QueueState::Queued
    };
    (queued.iter())
        .filter(|entry| entry.space() == Some(&space.id) && !asleep(entry))
        .collect()
}

/// Whether the ready marks of a space whose agent reports `agent` wait for
/// the user: a working agent never does, so its marks show again once its
/// turn ends.
pub fn marks_wait(agent: Option<AgentState>) -> bool {
    agent != Some(AgentState::Working)
}

/// Statuses that ask the same of the user share a row marker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    /// The user has something to answer, review or resume.
    YourTurn,
    /// An agent or process works.
    Busy,
    /// Nothing happens until something wakes it.
    Quiet,
    /// The workspace moves between states.
    Changing,
    Failed,
}

impl Group {
    /// The one-column row marker, whose shape stays readable without color.
    pub fn marker(self) -> &'static str {
        match self {
            Self::YourTurn => "●",
            Self::Busy => "◐",
            Self::Quiet => "○",
            Self::Changing => "◌",
            Self::Failed => "✗",
        }
    }
}

#[cfg(test)]
mod tests;
