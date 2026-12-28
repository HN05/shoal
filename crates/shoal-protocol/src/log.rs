use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_states::states;

use shoal_ids::space_ids::SpaceId;

use crate::{
    events::{EventCursor, EventKind, FileEvent, JournaledSpaceEvent, ShoalEvent, ShoalEventKind},
    space_names::{SpaceName, SpaceSelector},
    time::UnixTime,
    usage::Turn,
};

states!(
    LogFilter {
        Entries => "entries",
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LogTopic {
    pub space: Option<SpaceSelector>,
    pub filter: LogFilter,
    pub limit: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum LogEntry {
    Event(Box<JournaledSpaceEvent>),
    File(Box<FileEvent>),
    Shoal(Box<ShoalEvent>),
    Turn(Box<TurnEntry>),
}

/// The first turn of an agent after its start, which a log derives from
/// the usage of the turn's responses.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct TurnEntry {
    /// The change log entry of the usage of the turn's first response of
    /// its main agent.
    pub id: EventCursor,
    pub created_at: UnixTime,
    pub space_id: SpaceId,
    pub name: SpaceName,
    pub turn: Turn,
}

impl LogEntry {
    pub fn files_kept_on(&mut self, machine: &str) {
        if let Self::File(event) = self {
            event.details.file.copy.kept_on(machine);
        }
    }

    pub fn id(&self) -> EventCursor {
        match self {
            Self::Event(event) => event.id,
            Self::File(event) => event.id,
            Self::Shoal(event) => event.id,
            Self::Turn(entry) => entry.id,
        }
    }

    pub fn created_at(&self) -> UnixTime {
        match self {
            Self::Event(event) => event.created_at,
            Self::File(event) => event.created_at,
            Self::Shoal(event) => event.created_at,
            Self::Turn(entry) => entry.created_at,
        }
    }

    pub fn is_entry(&self) -> bool {
        let Self::Event(event) = self else {
            return matches!(self, Self::Shoal(_) | Self::Turn(_));
        };
        let event = &event.details.event;
        match event.kind() {
            EventKind::ItemActivity => !event.is_bulk(),
            kind => ENTRY_KINDS.contains(&kind),
        }
    }
}

const ENTRY_KINDS: [EventKind; 40] = [
    EventKind::Created,
    EventKind::Renamed,
    EventKind::RemovalStarted,
    EventKind::Removed,
    EventKind::Retained,
    EventKind::Restored,
    EventKind::Moved,
    EventKind::OutputsReset,
    EventKind::AgentStarted,
    EventKind::AgentStopped,
    EventKind::AgentExited,
    EventKind::WakeFailed,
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
