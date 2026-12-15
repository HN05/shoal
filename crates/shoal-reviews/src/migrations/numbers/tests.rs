use anyhow::Result;
use serde_json::json;
use shoal_store::test_support::schemas::SourceRecords;

use super::derive;

#[test]
fn each_workspace_numbers_its_reviews_from_1_in_the_order_they_began() -> Result<()> {
    let review = |id: i64, workspace: &str| json!({ "id": id, "workspace_id": workspace });
    let records = SourceRecords::new(&[(
        "reviews",
        vec![
            review(10, "work"),
            review(9, "work"),
            review(4, "side"),
            review(12, "side"),
        ],
    )])?;
    let mut numbers: Vec<(i64, u64)> = (derive(&records.sources())?.into_iter())
        .map(|(_, review)| {
            (
                review["id"].as_i64().unwrap(),
                review["number"].as_u64().unwrap(),
            )
        })
        .collect();
    numbers.sort_unstable();
    assert_eq!(numbers, [(4, 1), (9, 1), (10, 2), (12, 2)]);
    Ok(())
}
