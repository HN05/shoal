use rusqlite::{ToSql as _, types::ToSqlOutput};
use serde_json::json;

use super::*;

#[test]
fn a_summary_round_trips_with_its_id_and_number_out_of_its_json() {
    let summary = json!({
        "id": "work",
        "number": 7,
        "name": "work",
        "status": "working",
        "agent": true,
    });
    let space: SpaceSummary = serde_json::from_value(summary.clone()).unwrap();
    let stored = Stored::of(&space).unwrap();
    assert_eq!(stored.number, 7);
    let ToSqlOutput::Owned(rusqlite::types::Value::Text(kept)) = stored.summary.to_sql().unwrap()
    else {
        panic!("a summary is kept as text");
    };
    let kept: Value = serde_json::from_str(&kept).unwrap();
    assert_eq!(
        (kept["message"].get(ID), kept["message"].get(NUMBER)),
        (None, None)
    );
    let read = stored.summary(&space.id).unwrap();
    assert_eq!(serde_json::to_value(read).unwrap(), summary);
}
