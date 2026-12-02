use super::*;

/// Completions as their rows keep them, which take every part of their
/// shape.
pub(super) fn samples() -> Vec<StoredRow> {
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
    serde_json::from_value(serde_json::Value::Array(samples)).unwrap()
}

/// The causes the first samples leave out.
const CAUSES: [&str; 13] = [
    "idle",
    "issue",
    "completion",
    "missing_directory",
    "disk_space",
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
    let db = &shoal_store::test_support::write(&mut db).unwrap();
    let id = SpaceId::from("space");
    let failed = completion(Some("cleanup failed"));
    write(db, &id, &failed, EventCause::Idle)?;
    assert_eq!(read_with_cause(db, &id)?, Some((failed, EventCause::Idle)));
    Ok(())
}

#[test]
fn a_completion_is_journaled_unless_it_replaces_one_with_a_cleanup_error() {
    assert!(journals(false, None));
    assert!(journals(false, Some("cleanup failed")));
    assert!(journals(true, None));
    assert!(!journals(true, Some("cleanup failed")));
}
