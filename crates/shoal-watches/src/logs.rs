//! Which events of a space's log its watches tell of.
use shoal_protocol::events::EventKind;
use shoal_protocol::log::{LogEntry, LogFilter};

/// What a watch follows of a space's log.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Follow {
    of: Of,
    /// Whether it tells of how a turn ended.
    turns: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Of {
    Work,
    Log,
}

impl Follow {
    /// What its work comes to, as a watch of the space itself tells.
    pub const WORK: Self = Self {
        of: Of::Work,
        turns: true,
    };
    /// Every entry, as a watch of its log tells.
    pub const LOG: Self = Self {
        of: Of::Log,
        turns: true,
    };

    /// The same of a space whose turns watches start.
    pub fn without_turns(self) -> Self {
        Self {
            turns: false,
            ..self
        }
    }

    pub fn kinds(self) -> Vec<EventKind> {
        (EventKind::ALL.iter().copied())
            .filter(|kind| match self.of {
                Of::Work => tells_of_work(*kind),
                Of::Log => in_log(*kind) && !follows_waking(*kind),
            })
            .filter(|kind| self.turns || !ends_turn(*kind))
            .collect()
    }

    /// `entry` in words; none where the watch leaves it out.
    pub fn text(self, entry: &LogEntry) -> Option<String> {
        let LogEntry::Event(event) = entry else {
            return None;
        };
        let kind = event.details.event.kind();
        let bulk = kind == EventKind::ItemActivity && !entry.is_entry();
        if bulk || !self.kinds().contains(&kind) {
            return None;
        }
        let (label, text) = shoal_protocol::events::text::line(&event.details);
        Some(match text.is_empty() {
            true => label.to_lowercase(),
            false => format!("{}: {text}", label.to_lowercase()),
        })
    }
}

fn in_log(kind: EventKind) -> bool {
    (LogFilter::Entries.kinds()).is_none_or(|kinds| kinds.contains(&kind.as_str()))
}

/// Whether an alert may make its recipient's log record `kind`. Telling a
/// space of those in its own log, or two spaces of each other's, would wake
/// them without end.
fn follows_waking(kind: EventKind) -> bool {
    matches!(
        kind,
        EventKind::AgentStarted
            | EventKind::AgentStopped
            | EventKind::AgentState
            | EventKind::AlertSent
            | EventKind::CommandRan
            | EventKind::GateDecided
    )
}

/// Whether a turn that an alert starts may end in `kind`.
fn ends_turn(kind: EventKind) -> bool {
    matches!(
        kind,
        EventKind::AgentExited | EventKind::WakeFailed | EventKind::RestoreFailed
    )
}

fn tells_of_work(kind: EventKind) -> bool {
    match kind {
        EventKind::SetupFailed
        | EventKind::Completed
        | EventKind::Undone
        | EventKind::Retained
        | EventKind::BranchChanged
        | EventKind::ReviewReady
        | EventKind::ReviewCleared
        | EventKind::BaseChanged
        | EventKind::ParentChanged
        | EventKind::Linked
        | EventKind::Unlinked
        | EventKind::ItemChanged
        | EventKind::ItemActivity
        | EventKind::Renamed
        | EventKind::Restored
        | EventKind::Moved
        | EventKind::AgentExited
        | EventKind::WakeFailed
        | EventKind::RestoreFailed
        | EventKind::ThreadOpened
        | EventKind::ThreadPosted
        | EventKind::ThreadForwarded
        | EventKind::ThreadResolved
        | EventKind::ApprovalRequested
        | EventKind::ApprovalDecided
        | EventKind::BlockerAdded
        | EventKind::BlockerRemoved
        | EventKind::BlockerCleared
        | EventKind::ChildCreated
        | EventKind::ChildRemoved
        | EventKind::Absorbed
        | EventKind::AbsorbedSpace
        | EventKind::Converted
        | EventKind::RemovalStarted
        | EventKind::Removed => true,
        EventKind::Created
        | EventKind::Ready
        | EventKind::AgentState
        | EventKind::DemoStarted
        | EventKind::DemoStopped
        | EventKind::SimulatorAcquired
        | EventKind::SimulatorReleased
        | EventKind::AgentStarted
        | EventKind::AgentStopped
        | EventKind::GateDecided
        | EventKind::AlertSent
        | EventKind::OutputsReset
        | EventKind::ProgressChanged
        | EventKind::JobEnded
        | EventKind::CommandRan
        | EventKind::NoMergeRuns
        | EventKind::CiCancelled => false,
    }
}

#[cfg(test)]
mod tests;
