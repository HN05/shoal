//! Migration 342: an approval request's record keeps only the fields Shoal
//! writes there.
use super::{
    approval_columns::{at_floor_with, stored},
    *,
};
use serde_json::{Value, json};

/// The record of the request stored under `key`.
fn record(db: &Connection, key: &str) -> Result<String> {
    Ok(db.query_row(
        "SELECT record FROM access_requests WHERE id=?1",
        [key],
        |row| row.get(0),
    )?)
}

#[test]
fn a_record_loses_the_fields_older_versions_left() -> Result<()> {
    let mut db = at_floor_with(&[stored("old", 1, json!({"id": 8, "routed": true}))])?;
    migrate(&mut db)?;
    let kept: Value = serde_json::from_str(&record(&db, "old")?)?;
    assert_eq!(
        kept,
        json!({
            "space": "worker", "specification": {"kind": "push"}, "lifetime": "request",
            "reason": "ship it", "created_at": 1, "decided_at": null, "routed": true,
        })
    );
    Ok(())
}
