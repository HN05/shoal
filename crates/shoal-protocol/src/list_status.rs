use crate::{
    model::{QueueEntry, RepositoryPart, RunningBuild, Space, Worktree},
    space_state::{AgentStage, Presence},
    state::{AgentState, QueueKind, QueueState, Sleep},
};

shoal_states::states! {
    /// Lists sort spaces by it in declaration order.
    #[derive(PartialOrd, Ord)]
    ListStatus: ValueEnum {
        Working => "working",
        ProcessRunning => "process-running",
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
        Moving => "moving",
        Queued => "queued",
        Blocked => "blocked",
        PreparationBlocked => "preparation-blocked",
        Waiting => "waiting",
        Asleep => "asleep",
        Inactive => "inactive",
        Finished => "finished",
    }
}

impl ListStatus {
    /// Whether a new space may start below a space with this status.
    pub fn takes_children(self) -> bool {
        !matches!(
            self,
            Self::Preparing
                | Self::PreparationBlocked
                | Self::Stopping
                | Self::Removing
                | Self::Moving
                | Self::Reconciling
                | Self::Restoring
                | Self::Updating
                | Self::Failed
        )
    }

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

    pub fn of_listed<W: RepositoryPart>(space: &Space<W>, entry: Option<&QueueEntry>) -> Self {
        let state = &space.space_state;
        match entry {
            Some(entry) if state.presence == Presence::Ready && !state.runs() => {
                Self::of_entry(entry)
            }
            _ => Self::of(space),
        }
    }

    pub fn of_queued<W: RepositoryPart>(space: &Space<W>, queued: &[QueueEntry]) -> Self {
        let entry = queued_in(space, queued).into_iter().next();
        Self::of_listed(space, entry)
    }

    /// As [`Self::of_queued`], but a task's space runs a process while a
    /// build of `running` names it.
    pub fn of_queued_or_running<W: RepositoryPart>(
        space: &Space<W>,
        queued: &[QueueEntry],
        running: &[RunningBuild],
    ) -> Self {
        let builds = |build: &RunningBuild| build.space_id == space.id;
        match space.task().is_some() && running.iter().any(builds) {
            true => Self::ProcessRunning,
            false => Self::of_queued(space, queued),
        }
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

    pub fn sleeping(state: AgentState, sleep: Option<Sleep>) -> Self {
        match (state, sleep) {
            (AgentState::Idle, Some(_)) => Self::Asleep,
            (state, _) => Self::agent(state),
        }
    }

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
        .filter(|entry| entry.space() == Some(&space.id) && entry.listed() && !asleep(entry))
        .collect()
}

/// Whether the ready marks of a space whose agent reports `agent` wait for
/// the user: a working agent never does, so its marks show again once its
/// turn ends.
pub fn marks_wait(agent: Option<AgentState>) -> bool {
    agent != Some(AgentState::Working)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    YourTurn,
    Busy,
    Quiet,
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
