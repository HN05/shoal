use shoal_protocol::{status::ReportedStatus, test_support::pooled_task, time::UnixTime};

use super::text;
use crate::cli::output::Palette;

#[test]
fn a_pooled_space_names_the_pool_and_no_kind() {
    let hub: shoal_protocol::hub::Member = serde_json::from_value(serde_json::json!({
        "id": "desk", "number": 1, "kind": "machine", "name": "desk", "version": null,
        "joined_at": 1, "last_seen": null, "connected": true, "hub": true,
    }))
    .unwrap();
    let task = pooled_task("pooled", 7, "laptop", (None, 0));
    let reported = ReportedStatus {
        space: task.listed(&hub.id, UnixTime::from_seconds(0)),
        machine: hub,
        pooled: true,
    };
    let text = text(&reported, Palette::stdout(true));
    assert!(
        text.contains("none yet, it waits in the hub's pool"),
        "{text}"
    );
    assert!(!text.contains("Kind:"), "{text}");
}
