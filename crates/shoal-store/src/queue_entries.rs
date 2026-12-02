//! What a queue entry keeps in its record: each value that no constraint,
//! index or lifecycle of its row names.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_protocol::agent::Agent;
use shoal_protocol::config::modes::ModeName;
use shoal_protocol::space_names::SpaceName;
use shoal_protocol::time::UnixTime;

use crate::records::Json;

crate::stored_record! {
    /// What a queue entry keeps beside its columns.
    pub EntryRecord(StoredEntry) in agent_queue.record;
    samples = vec![
        StoredEntry {
            name: "fix-login".into(),
            agent: "claude".into(),
            created_at: UnixTime::from_seconds(1_795_721_037),
            mode: Some("worker".into()),
            issue_title: Some("Fix the login".into()),
            base_branch: Some("main".into()),
            seen_at: Some(UnixTime::from_seconds(1_795_721_040)),
            starts_at_once: true,
            stop_reason: Some("memory is low".into()),
            wakes_when: Some("memory is free".into()),
        },
        StoredEntry::new("restore".into(), "codex".into(), UnixTime::from_seconds(1_795_721_037)),
    ];
}

/// What a queue entry's row keeps in its record.
#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub struct StoredEntry {
    /// The name of the space it starts in.
    pub name: SpaceName,
    pub agent: Agent,
    /// When it joined the queue.
    pub created_at: UnixTime,
    /// The mode a launch's agent starts in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<ModeName>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue_title: Option<String>,
    /// The branch a job's workspace builds on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_branch: Option<String>,
    /// When its start was last asked for or seen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen_at: Option<UnixTime>,
    /// Whether it starts once its preparation ends, whatever the queue
    /// holds.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub starts_at_once: bool,
    /// Why Shoal stopped the agent a restore brings back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop_reason: Option<String>,
    /// What a restore Shoal queued on its own waits for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wakes_when: Option<String>,
}

impl StoredEntry {
    /// The record of an entry named `name` that starts `agent`, which
    /// joined the queue `at`.
    pub fn new(name: SpaceName, agent: Agent, at: UnixTime) -> Self {
        Self {
            name,
            agent,
            created_at: at,
            mode: None,
            issue_title: None,
            base_branch: None,
            seen_at: None,
            starts_at_once: false,
            stop_reason: None,
            wakes_when: None,
        }
    }

    pub fn json(self) -> Json<EntryRecord> {
        Json::new(self)
    }
}
