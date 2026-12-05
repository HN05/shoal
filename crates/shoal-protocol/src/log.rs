//! A space's log, or Shoal's, as the daemon's event journal holds them.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_states::states;

use crate::{
    events::{EventCursor, EventKind, FileEvent, JournaledSpaceEvent, ShoalEvent, ShoalEventKind},
    space_names::SpaceSelector,
    time::UnixTime,
};

states!(
    /// Which events a log shows.
    LogFilter {
        /// The events of the space's life and Shoal's own events.
        Entries => "entries",
        /// Every event the journal holds for the log.
        All => "all",
    }
);

impl LogFilter {
    /// The kinds of the events the filter may show, by which a read
    /// selects them; none for every kind. Forge activity is among them,
    /// though the filter shows only the activity
    /// [`LogEntry::is_entry`] names.
    pub fn kinds(self) -> Option<Vec<&'static str>> {
        match self {
            Self::All => None,
            Self::Entries => {
                let spaces = ENTRY_KINDS.iter().chain([&EventKind::ItemActivity]);
                let shoal = ShoalEventKind::ALL.iter().map(|kind| kind.as_str());
                Some(spaces.map(|kind| kind.as_str()).chain(shoal).collect())
            }
        }
    }
}

/// The entries of a space's log, or Shoal's without `space`, that a
/// subscription follows: the newest `limit` that `filter` shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LogTopic {
    pub space: Option<SpaceSelector>,
    pub filter: LogFilter,
    pub limit: u32,
}

/// One event of a log, as `shoal internal events` prints it.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum LogEntry {
    Event(Box<JournaledSpaceEvent>),
    File(Box<FileEvent>),
    Shoal(Box<ShoalEvent>),
}

impl LogEntry {
    /// The entry as a machine other than `machine`, which keeps the file
    /// it records, reads it.
    pub fn files_kept_on(&mut self, machine: &str) {
        if let Self::File(event) = self {
            event.details.file.copy.kept_on(machine);
        }
    }

    /// The journal ID, which orders a log's entries.
    pub fn id(&self) -> EventCursor {
        match self {
            Self::Event(event) => event.id,
            Self::File(event) => event.id,
            Self::Shoal(event) => event.id,
        }
    }

    pub fn created_at(&self) -> UnixTime {
        match self {
            Self::Event(event) => event.created_at,
            Self::File(event) => event.created_at,
            Self::Shoal(event) => event.created_at,
        }
    }

    /// Whether [`LogFilter::Entries`] shows the event: Shoal's events, and
    /// the events of spaces that filter names.
    pub fn is_entry(&self) -> bool {
        let Self::Event(event) = self else {
            return matches!(self, Self::Shoal(_));
        };
        let event = &event.details.event;
        match event.kind() {
            EventKind::ItemActivity => !event.is_bulk(),
            kind => ENTRY_KINDS.contains(&kind),
        }
    }
}

/// The events of spaces the log shows, apart from forge activity.
const ENTRY_KINDS: [EventKind; 37] = [
    EventKind::Created,
    EventKind::Renamed,
    EventKind::RemovalStarted,
    EventKind::Removed,
    EventKind::Retained,
    EventKind::Restored,
    EventKind::AgentStarted,
    EventKind::AgentStopped,
    EventKind::AgentExited,
    EventKind::RestoreFailed,
    EventKind::ReviewReady,
    EventKind::ReviewCleared,
    EventKind::Completed,
    EventKind::Undone,
    EventKind::Linked,
    EventKind::Unlinked,
    EventKind::ItemChanged,
    EventKind::ThreadOpened,
    EventKind::ThreadPosted,
    EventKind::ThreadForwarded,
    EventKind::ThreadResolved,
    EventKind::ApprovalRequested,
    EventKind::ApprovalDecided,
    EventKind::GateDecided,
    EventKind::AlertSent,
    EventKind::ChildCreated,
    EventKind::ChildRemoved,
    EventKind::ParentChanged,
    EventKind::Absorbed,
    EventKind::AbsorbedSpace,
    EventKind::JobEnded,
    EventKind::CommandRan,
    EventKind::NoMergeRuns,
    EventKind::CiCancelled,
    EventKind::BlockerAdded,
    EventKind::BlockerRemoved,
    EventKind::BlockerCleared,
];

#[cfg(test)]
mod tests;
