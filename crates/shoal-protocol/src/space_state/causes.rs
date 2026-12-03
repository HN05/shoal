//! The spec's names for why an agent sleeps or stopped, which
//! `specs/spaces.qnt` models, mapped from the [`EndCause`] Shoal records.
use crate::agent_ends::EndCause;

shoal_states::states!(
    /// What put an agent to sleep, as the spec's `SleepReason` names it.
    SleepReason {
        SleptIdle => "slept_idle",
        MakingRoom => "making_room",
        TurnRetry => "turn_retry",
        SleptBlocked => "slept_blocked",
        Protection => "protection",
        OutsideSignal => "outside_signal",
        Shutdown => "shutdown",
    }
);

shoal_states::states!(
    /// What left an agent stopped until `shoal resume`, as the spec's
    /// `StopCause` names it.
    StopCause {
        /// `shoal stop`, or a signal from the agent's own terminal.
        UserStop => "user_stop",
        OwnExit => "own_exit",
        CrashSignal => "crash_signal",
        SpaceRemoved => "space_removed",
        MovedAway => "moved_away",
        /// `shoal done` cancelled the restore Shoal would have carried out.
        WorkDone => "work_done",
        RestartFailed => "restart_failed",
        /// An agent of an earlier boot with no session to resume.
        Lost => "lost",
    }
);

impl SleepReason {
    /// The sleep `cause` put an agent in. A cause that stops an agent for
    /// good, such as `shoal stop`, puts it to sleep only through the restore
    /// a shutdown's save queues, which the spec counts as a stop from
    /// outside.
    pub fn of(cause: &EndCause) -> Self {
        match cause {
            EndCause::IdleSleep => Self::SleptIdle,
            EndCause::MakingRoom => Self::MakingRoom,
            EndCause::RateLimited | EndCause::TurnRetry => Self::TurnRetry,
            EndCause::Blocked => Self::SleptBlocked,
            EndCause::Pressure { .. }
            | EndCause::DiskSpace { .. }
            | EndCause::OomKill
            | EndCause::Restart
            | EndCause::Unrecorded { .. } => Self::Protection,
            EndCause::Shutdown
            | EndCause::DaemonStop
            | EndCause::WalkedAway
            | EndCause::MachineSleep
            | EndCause::MachinePause
            | EndCause::MachineDown => Self::Shutdown,
            EndCause::Signal(_)
            | EndCause::Unreported
            | EndCause::Unknown
            | EndCause::Refused { .. }
            | EndCause::RecoveryDisabled
            | EndCause::RestoreFailed { .. }
            | EndCause::WorkDone
            | EndCause::RestartsElsewhere
            | EndCause::UserStop
            | EndCause::RestoreCancelled
            | EndCause::Moving
            | EndCause::TakenOver
            | EndCause::Repair
            | EndCause::Conversion
            | EndCause::Handoff
            | EndCause::Removal
            | EndCause::DemoStop
            | EndCause::DemoReplaced { .. }
            | EndCause::JobRunFinished
            | EndCause::JobUntaken
            | EndCause::JobRerun { .. } => Self::OutsideSignal,
        }
    }
}

impl StopCause {
    /// The stop `cause` left an agent in; none for one that exited on its
    /// own. A cause Shoal restores from that left the agent stopped had its
    /// restore cancelled: by `shoal done` once the space's work is `done`,
    /// and otherwise by a stop. A session's signal and an OOM kill are such
    /// causes, since Shoal restores the agent after each.
    pub fn of(cause: Option<&EndCause>, done: bool) -> Self {
        let Some(cause) = cause else {
            return Self::OwnExit;
        };
        match cause {
            EndCause::UserStop
            | EndCause::RestoreCancelled
            | EndCause::Unrecorded { .. }
            | EndCause::Repair
            | EndCause::Conversion
            | EndCause::Handoff
            | EndCause::Refused { .. }
            | EndCause::DemoStop
            | EndCause::DemoReplaced { .. }
            | EndCause::JobRunFinished
            | EndCause::JobUntaken
            | EndCause::JobRerun { .. } => Self::UserStop,
            EndCause::Unknown => Self::OwnExit,
            EndCause::Removal => Self::SpaceRemoved,
            EndCause::Moving | EndCause::TakenOver => Self::MovedAway,
            EndCause::Restart | EndCause::RestartsElsewhere | EndCause::RestoreFailed { .. } => {
                Self::RestartFailed
            }
            EndCause::WorkDone | EndCause::RecoveryDisabled => Self::WorkDone,
            EndCause::MachineDown => Self::Lost,
            EndCause::IdleSleep
            | EndCause::MakingRoom
            | EndCause::Blocked
            | EndCause::RateLimited
            | EndCause::TurnRetry
            | EndCause::Pressure { .. }
            | EndCause::DiskSpace { .. }
            | EndCause::Shutdown
            | EndCause::DaemonStop
            | EndCause::WalkedAway
            | EndCause::MachineSleep
            | EndCause::MachinePause
            | EndCause::Signal(_)
            | EndCause::Unreported
            | EndCause::OomKill
                if done =>
            {
                Self::WorkDone
            }
            EndCause::IdleSleep
            | EndCause::MakingRoom
            | EndCause::Blocked
            | EndCause::RateLimited
            | EndCause::TurnRetry
            | EndCause::Pressure { .. }
            | EndCause::DiskSpace { .. }
            | EndCause::Shutdown
            | EndCause::DaemonStop
            | EndCause::WalkedAway
            | EndCause::MachineSleep
            | EndCause::MachinePause
            | EndCause::Signal(_)
            | EndCause::Unreported
            | EndCause::OomKill => Self::UserStop,
        }
    }
}

#[cfg(test)]
mod tests;
