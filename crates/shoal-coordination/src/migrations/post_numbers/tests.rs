use anyhow::Result;
use serde_json::json;
use shoal_store::test_support::schemas::SourceRecords;

use super::derive;

#[test]
fn each_thread_numbers_its_posts_from_1_in_posting_order() -> Result<()> {
    let post = |id: i64, thread: i64| json!({ "id": id, "thread_id": thread, "text": "Postgres?" });
    let records = SourceRecords::new(&[(
        "thread_posts",
        vec![post(3, 1), post(4, 2), post(9, 1), post(12, 1)],
    )])?;
    let numbers: Vec<(i64, u64)> = (derive(&records.sources())?.into_iter())
        .map(|(_, post)| {
            (
                post["id"].as_i64().unwrap(),
                post["number"].as_u64().unwrap(),
            )
        })
        .collect();
    assert_eq!(numbers, [(3, 1), (4, 1), (9, 2), (12, 3)]);
    Ok(())
}
