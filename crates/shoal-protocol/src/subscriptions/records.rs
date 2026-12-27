use shoal_ids::{queue_entry_ids::QueueEntryId, repository_ids::RepositoryId, space_ids::SpaceId};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_refs::CommitId;
use shoal_states::states;

use crate::{
    alerts::Alert,
    approvals::ApprovalRequest,
    forge::{
        ci::check_state::CheckState,
        items::{item::Item, link::LinkKind},
        updates::SnapshotState,
    },
    model::{Relation, Repository, Space},
    threads::Thread,
    transcripts::ReportedSession,
};

states!(
    Topic: Variants {
        Repositories => "repositories",
        Spaces => "spaces",
        Links => "links",
        Sessions => "sessions",
        Threads => "threads",
        Approvals => "approvals",
        Alerts => "alerts",
    }
);

states!(
    #[derive(PartialOrd, Ord)]
    RecordKind {
        Repository => "repository",
        Space => "space",
        Link => "link",
        Sessions => "sessions",
        Thread => "thread",
        Approval => "approval",
        Alert => "alert",
        LogEntry => "log_entry",
        OpenItems => "open_items",
        OpenItem => "open_item",
    }
);

/// What names a record among those of its kind. The ID is opaque: compare
/// it, never parse it.
#[derive(
    Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
pub struct RecordKey {
    pub kind: RecordKind,
    pub id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", content = "record", rename_all = "snake_case")]
pub enum Record {
    Repository(Repository),
    Space(Box<SpaceRecord>),
    Link(Box<Link>),
    Sessions(ReportedSessions),
    Thread(Box<Thread>),
    Approval(Box<ApprovalRequest>),
    Alert(Alert),
    LogEntry(Box<crate::log::LogEntry>),
    OpenItems(RepositoryItems),
    OpenItem(Box<OpenItem>),
}

impl Record {
    pub fn key(&self) -> RecordKey {
        let (kind, id) = match self {
            Self::Repository(record) => (RecordKind::Repository, record.id.to_string()),
            Self::Space(record) => (RecordKind::Space, record.space.id.to_string()),
            Self::Link(record) => (RecordKind::Link, record.id.clone()),
            Self::Sessions(record) => (RecordKind::Sessions, record.space_id.to_string()),
            Self::Thread(record) => (RecordKind::Thread, record.number.thread().to_string()),
            Self::Approval(record) => (RecordKind::Approval, record.key.clone()),
            Self::Alert(record) => (RecordKind::Alert, alert_key(record)),
            // Padded, so keys sort as the log does.
            Self::LogEntry(record) => (RecordKind::LogEntry, format!("{:020}", record.id())),
            Self::OpenItems(record) => (RecordKind::OpenItems, record.repository_id.to_string()),
            Self::OpenItem(record) => (
                RecordKind::OpenItem,
                format!("{}/{}", record.repository_id, record.item.url),
            ),
        };
        RecordKey { kind, id }
    }
}

/// The user has at most one record of an alert, and so does each space.
fn alert_key(alert: &Alert) -> String {
    match &alert.recipient {
        None => alert.id.to_string(),
        Some(space) => format!("{}/{}", alert.id, space.id),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SpaceRecord {
    pub space: Space,
    pub agent: Option<AgentActivity>,
}

states!(
    ActivityState {
        Working => "working",
        Waiting => "waiting",
        Idle => "idle",
        Running => "running",
        Queued => "queued",
        Starting => "starting",
        Failed => "failed",
        Stopped => "stopped",
        Unconfirmed => "unconfirmed",
    }
);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AgentActivity {
    pub state: ActivityState,
    pub agent: Option<crate::agent::Agent>,
    pub since: Option<crate::time::UnixTime>,
    /// The turn a running agent is in, as its space counts the turns its
    /// agents started; unknown until the agent reports one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<i64>,
    /// The thread a running agent works for, which its edits go to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<crate::item_numbers::ItemNumber>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Link {
    pub id: String,
    pub space_id: SpaceId,
    pub kind: LinkKind,
    pub url: crate::forge::items::reference::ItemRef,
    pub relation: Relation,
    pub title: Option<String>,
    pub state: Option<SnapshotState>,
    pub head: Option<CommitId>,
    pub checks: Vec<Check>,
    pub conflict: Option<bool>,
    /// What the daemon could not read when it last looked, such as CI
    /// checks; what it covers may be older than the rest.
    pub lookup_errors: Vec<LookupError>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ReportedSessions {
    pub space_id: SpaceId,
    pub sessions: Vec<ReportedSession>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Check {
    pub name: String,
    pub state: CheckState,
    pub complete: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LookupError {
    pub source: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RepositoryItems {
    pub repository_id: RepositoryId,
    pub read_at: Option<crate::time::UnixTime>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct OpenItem {
    pub repository_id: RepositoryId,
    pub item: Item,
    pub spaces: Vec<LinkingSpace>,
    pub queued: Vec<QueuedLaunch>,
    pub blocks: Vec<SpaceId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LinkingSpace {
    pub space_id: SpaceId,
    pub relation: Relation,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct QueuedLaunch {
    pub entry: QueueEntryId,
    pub blockers: Vec<String>,
    pub held_by: Option<crate::model::HeldBy>,
}
