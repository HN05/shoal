//! Triggers and the runtime state the daemon keeps for each.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{queue_entry_ids::QueueEntryId, repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_states::states;

use crate::{forge::items::reference::ItemRef, time::UnixTime};

states!(
    /// Where a trigger's firings come from.
    SourceKind: Variants {
        /// Clock times or an interval.
        Timer => "timer",
        /// HTTP requests to the daemon's webhook listener.
        Webhook => "webhook",
        /// Open issues that match its conditions while no space works on
        /// them.
        UnownedIssue => "unowned_issue",
        /// Open PRs that match its conditions.
        PullRequest => "pull_request",
    }
);

states!(
    /// What made a trigger fire.
    RunOrigin: Variants {
        /// Its source.
        Source => "source",
        /// `shoal trigger run`.
        Manual => "manual",
    }
);

states!(
    /// What became of a firing that reached a run.
    RunOutcome: Variants {
        /// It launched, starting the space it names.
        Started => "started",
        /// It sent its task to the agent of the space it names, which the
        /// trigger started for the same subject.
        Continued => "continued",
        /// It waits for the agent of the trigger's last space to stop.
        Queued => "queued",
        /// It did not launch: its overlap skipped it, or it came too late
        /// to catch up.
        Skipped => "skipped",
        /// Its key matched a run's within the key window.
        Duplicate => "duplicate",
        /// It could not launch, for the reason it records.
        Failed => "failed",
    }
);

states!(
    /// What `shoal trigger` does to a trigger's runtime state.
    TriggerAction: Variants {
        Pause => "pause",
        Resume => "resume",
        Run => "run",
    }
);

/// What became of a firing `shoal trigger run` made.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum Fired {
    /// It reached a run.
    Ran { run: TriggerRun },
    /// The filter dropped it, at the first condition that did not hold.
    Dropped {
        condition: String,
        /// The issue or PR a polling source fired for.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        item: Option<ItemRef>,
    },
}

/// One run of a trigger, as its history keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TriggerRun {
    /// When it fired, or the scheduled time it skipped.
    pub at: UnixTime,
    pub origin: RunOrigin,
    pub outcome: RunOutcome,
    /// Why it skipped or failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The space it started or continued, or the one it waits for while
    /// queued.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space_id: Option<SpaceId>,
    /// The agent queue entry of a new space's launch that waited there
    /// before it opened its space, or that a queued run waits for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queue_entry: Option<QueueEntryId>,
    /// The issue or PR a polling source fired for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<ItemRef>,
}

/// A configured trigger with its runtime state, as `shoal trigger ls`
/// lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TriggerStatus {
    pub name: String,
    /// The registered repository whose config defines it; none for the
    /// global config's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<RepositoryId>,
    pub source: SourceKind,
    pub paused: bool,
    /// When its source fires next, while it is active.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_at: Option<UnixTime>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_run: Option<TriggerRun>,
    /// The issues an `unowned_issue` trigger matched while unowned at its
    /// last pass, which it fires for once they are due.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pending: Vec<PendingIssue>,
}

/// An issue an `unowned_issue` trigger matched while no space works on it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PendingIssue {
    pub url: ItemRef,
    /// When it last began to match while unowned.
    pub unowned_since: UnixTime,
    /// When the trigger fires for it, unless it gains an owner first.
    pub due_at: UnixTime,
}

/// An HTTP request to a webhook trigger, or the sample `shoal trigger run`
/// gives one.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WebhookRequest {
    /// Its headers in the order sent, a repeated one once per value.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub headers: Vec<(String, String)>,
    /// Its query parameters, decoded, in the order sent.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub query: Vec<(String, String)>,
    /// Its body as text.
    #[serde(default)]
    pub body: String,
}

impl WebhookRequest {
    /// The first value of the header `name`, whatever its case.
    pub fn header(&self, name: &str) -> Option<&str> {
        (self.headers.iter())
            .find(|(header, _)| header.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}
