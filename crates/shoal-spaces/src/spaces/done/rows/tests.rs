use super::*;

/// Completions as their records keep them, which take every part of their
/// shape.
pub(super) fn samples() -> Vec<StoredRow> {
    let samples = (column_samples().into_iter().enumerate()).map(|(index, mut sample)| {
        sample["space_id"] = serde_json::json!(format!("space-{index}"));
        sample
    });
    serde_json::from_value(serde_json::Value::Array(samples.collect())).unwrap()
}

/// Completions as core's space_completion rows kept them.
fn column_samples() -> Vec<serde_json::Value> {
    let mut samples = vec![
        serde_json::json!({"head": "a".repeat(40), "cleanup": true, "integrated": false,
            "results": [{"id": 3, "name": "report.md"}], "summary": "found it",
            "cause": "manual", "error": "cleanup failed"}),
        serde_json::json!({"head": "b".repeat(40), "cleanup": false, "integrated": true,
            "cause": "pr"}),
    ];
    samples.extend(CAUSES.iter().map(|cause| {
        serde_json::json!({"head": "c".repeat(40), "cleanup": false, "integrated": false,
            "cause": cause})
    }));
    samples
}

shoal_store::stored_record! {
    /// What core's space_completion table keeps of a completion beside its
    /// space. No code reads it since the completions moved into records:
    /// core keeps the table, which the spaces' migration reads, until the
    /// floor passes that migration.
    CompletionColumn(ColumnRecord) in space_completion.record;
    samples = serde_json::from_value(serde_json::Value::Array(column_samples())).unwrap();
}

#[derive(Serialize, Deserialize, JsonSchema)]
struct ColumnRecord {
    #[serde(flatten)]
    completion: StoredCompletion,
    cause: EventCause,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

/// The causes the first samples leave out.
const CAUSES: [&str; 14] = [
    "idle",
    "issue",
    "completion",
    "missing_directory",
    "disk_space",
    "requested",
    "merged",
    "removed",
    "parent",
    "repository",
    "parent_completion",
    "start_failed",
    "blocker",
    "absorbed",
];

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
fn a_completion_round_trips_through_its_record() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let id = SpaceId::from("space");
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED)?;
    shoal_store::test_support::seeds::bare_space(db, &id)?;
    let failed = completion(Some("cleanup failed"));
    write(db, &id, &failed, EventCause::Idle)?;
    assert_eq!(
        read_with_cause(&db.state(), &id),
        Some((failed, EventCause::Idle))
    );
    Ok(())
}

#[test]
fn a_completion_is_journaled_unless_it_replaces_one_with_a_cleanup_error() {
    assert!(journals(false, None));
    assert!(journals(false, Some("cleanup failed")));
    assert!(journals(true, None));
    assert!(!journals(true, Some("cleanup failed")));
}

/// The kinds of the completion events the journal keeps of the space `id`,
/// oldest first.
fn completion_events(db: &rusqlite::Connection, id: &SpaceId) -> Result<Vec<String>> {
    let kinds = shoal_store::test_support::journal::kinds(db, id)?.into_iter();
    Ok(kinds
        .filter(|kind| kind == "completed" || kind == "undone")
        .collect())
}

#[test]
fn a_completion_and_its_withdrawal_reach_the_space_s_journal() -> Result<()> {
    use shoal_store::test_support::{migrated_with, seeds, write_with};
    let mut db = migrated_with(crate::migrations::TESTED)?;
    let id = SpaceId::from("space");
    let tx = write_with(&mut db, crate::migrations::TESTED)?;
    seeds::bare_space(&tx, &id)?;
    write(&tx, &id, &completion(None), EventCause::Manual)?;
    tx.commit()?;
    let tx = write_with(&mut db, crate::migrations::TESTED)?;
    assert!(forget(&tx, &id).is_some());
    tx.commit()?;
    assert_eq!(completion_events(&db, &id)?, ["completed", "undone"]);
    Ok(())
}
