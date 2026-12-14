use anyhow::Result;
use serde_json::{Value, json};
use shoal_store::test_support::schemas::SourceRecords;

use super::derive;

/// The party numbers derived from thread 1, opened in the live space
/// `work` and held by `holder`, beside thread 2, which the removed space
/// `gone` opened as its number 1.
fn derived_for(holder: &str) -> Result<Vec<Value>> {
    let records = SourceRecords::new(&[
        ("spaces", vec![json!({ "id": "work", "number": 3 })]),
        ("removed_spaces", vec![json!({ "space_id": "gone" })]),
        (
            "threads",
            vec![
                json!({ "id": 1, "number": 1 }),
                json!({ "id": 2, "number": 1 }),
            ],
        ),
        (
            "thread_states",
            vec![
                json!({ "id": 1, "space_id": "work", "holder_id": holder }),
                json!({ "id": 2, "space_id": "gone", "holder_id": "gone" }),
            ],
        ),
    ])?;
    Ok((derive(&records.sources())?.into_iter())
        .map(|(_, record)| record)
        .collect())
}

#[test]
fn a_removed_holder_a_restore_may_bring_back_numbers_its_thread_past_its_own() -> Result<()> {
    assert_eq!(
        derived_for("gone")?,
        [json!({ "space_id": "gone", "number": 2, "thread_id": 1 })]
    );
    Ok(())
}

#[test]
fn a_holder_without_a_record_numbers_no_thread() -> Result<()> {
    assert_eq!(derived_for("lost")?, Vec::<Value>::new());
    Ok(())
}
