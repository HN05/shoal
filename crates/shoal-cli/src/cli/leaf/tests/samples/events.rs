//! The integration stream: each kind of log entry, and a gap.
use anyhow::Result;
use serde_json::json;
use shoal_protocol::events::EventItem;

use crate::cli::leaf::tests::decoded;

pub(in crate::cli::leaf::tests) fn items() -> Result<Vec<EventItem>> {
    let mut items = super::log::values();
    items.push(json!({"type": "gap", "since": 100, "oldest_id": 140, "latest_id": 212}));
    decoded(items)
}
