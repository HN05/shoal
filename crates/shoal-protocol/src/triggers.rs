use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{queue_entry_ids::QueueEntryId, repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_states::states;

use crate::{forge::items::reference::ItemRef, time::UnixTime};

states!(
    SourceKind: Variants {
        Timer => "timer",
        Webhook => "webhook",
        UnownedIssue => "unowned_issue",
        PullRequest => "pull_request",
    }
);

states!(
    RunOrigin: Variants {
        Source => "source",
        Manual => "manual",
    }
);

states!(
    RunOutcome: Variants {
        Started => "started",
        Continued => "continued",
        Queued => "queued",
        Launching => "launching",
        Skipped => "skipped",
        Duplicate => "duplicate",
        Failed => "failed",
    }
);

states!(
    TriggerAction: Variants {
        Pause => "pause",
        Resume => "resume",
        Run => "run",
    }
);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum Fired {
    Ran {
        run: TriggerRun,
    },
    Dropped {
        condition: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        item: Option<ItemRef>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TriggerRun {
    pub at: UnixTime,
    pub origin: RunOrigin,
    pub outcome: RunOutcome,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space_id: Option<SpaceId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queue_entry: Option<QueueEntryId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<ItemRef>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TriggerStatus {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<RepositoryId>,
    pub source: SourceKind,
    pub paused: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_at: Option<UnixTime>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_run: Option<TriggerRun>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pending: Vec<PendingIssue>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PendingIssue {
    pub url: ItemRef,
    pub unowned_since: UnixTime,
    pub due_at: UnixTime,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WebhookRequest {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub headers: Vec<(String, String)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub query: Vec<(String, String)>,
    #[serde(default)]
    pub body: String,
}

impl WebhookRequest {
    pub fn header(&self, name: &str) -> Option<&str> {
        (self.headers.iter())
            .find(|(header, _)| header.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}
