use anyhow::Result;
use serde_json::{Value, json};
use shoal_store::test_support::schemas::SourceRecords;

use super::derive;

#[test]
fn a_review_holds_its_findings_for_the_workspace_it_reviews() -> Result<()> {
    let root = shoal_ids::space_ids::SpaceId::root().to_string();
    let thread = |id: i64, review: Option<i64>, space: &str, holder: &str| json!({ "id": id, "review_id": review, "space_id": space, "holder_id": holder, "created_at": 7 });
    let spaces = vec![
        json!({ "id": "work" }),
        json!({ "id": "own" }),
        json!({ "id": "lead" }),
    ];
    let reviews = vec![
        json!({ "id": 4, "workspace_id": "work" }),
        json!({ "id": 5, "workspace_id": "own" }),
        json!({ "id": 6, "workspace_id": "gone" }),
        json!({ "id": 7, "workspace_id": "work" }),
    ];
    let threads = vec![
        thread(1, Some(4), "lead", "work"),
        thread(2, Some(5), "own", &root),
        thread(3, None, "lead", "work"),
        thread(4, Some(6), "gone", &root),
        // A finding its holder forwarded up to the space above.
        thread(5, Some(7), "lead", "lead"),
        thread(6, Some(8), "lead", "work"),
    ];
    let records = SourceRecords::new(&[
        ("spaces", spaces),
        ("reviews", reviews),
        ("thread_states", threads),
    ])?;
    let holds: Vec<Value> = (derive(&records.sources())?.into_iter())
        .map(|(_, hold)| hold)
        .collect();
    let kept: Vec<(i64, &Value)> = (holds.iter())
        .map(|hold| (hold["thread_id"].as_i64().unwrap(), &hold["keeper"]))
        .collect();
    let review = |review: i64, workspace: &str| json!({ "by": "review", "review_id": review, "workspace_id": workspace });
    assert_eq!(
        kept,
        [
            (1, &review(4, "work")),
            (2, &review(5, "own")),
            (5, &review(7, "work"))
        ],
        "{holds:#?}"
    );
    Ok(())
}
