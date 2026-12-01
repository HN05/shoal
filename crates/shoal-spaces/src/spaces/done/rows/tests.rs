use super::*;

/// Completions as their rows keep them, which take every part of their
/// shape.
pub(super) fn samples() -> Vec<StoredCompletion> {
    let samples = serde_json::json!([
        {"head": "a".repeat(40), "cleanup": true, "integrated": false,
            "results": [{"id": 3, "name": "report.md"}], "summary": "found it"},
        {"head": "b".repeat(40), "cleanup": false, "integrated": true},
    ]);
    serde_json::from_value(samples).unwrap()
}

fn completion(error: Option<&str>) -> Completion {
    Completion {
        head: "a".repeat(40).parse().unwrap(),
        cleanup: true,
        integrated: false,
        results: Vec::new(),
        summary: Some("found it".into()),
        error: error.map(str::to_owned),
    }
}

#[test]
fn a_completion_round_trips_through_its_columns_and_json() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let db = &shoal_store::test_support::write(&mut db).unwrap();
    let id = SpaceId::from("space");
    let failed = completion(Some("cleanup failed"));
    write(db, &id, &failed, EventCause::Manual)?;
    let (record, error): (String, Option<String>) =
        db.query_row("SELECT record,error FROM space_completion", [], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })?;
    assert!(!record.contains("error"), "{record}");
    assert_eq!(error.as_deref(), Some("cleanup failed"));
    assert_eq!(read(db, &id)?, Some(failed));
    Ok(())
}
