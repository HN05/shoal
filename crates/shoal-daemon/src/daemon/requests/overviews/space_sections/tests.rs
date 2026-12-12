use serde_json::json;

use super::*;

fn checkpoint(number: u64) -> Checkpoint {
    serde_json::from_value(json!({
        "workspace_id": "w1",
        "repository_id": "r1",
        "number": number,
        "cause": "manual",
        "head": "a".repeat(40),
        "commit": "b".repeat(40),
        "branch": null,
        "files_omitted": false,
        "created_at": 0,
        "expires_at": 0,
    }))
    .unwrap()
}

#[tokio::test]
async fn every_page_of_checkpoints_is_read_after_the_last_one_shown() {
    let read = |after: Option<CheckpointNumber>| async move {
        let start = after.map_or(1, |after| after.get() + 1);
        let page = (start..=5).take(2).map(checkpoint).collect::<Vec<_>>();
        Ok(Some(page))
    };
    let numbers: Vec<u64> = (every_checkpoint(read).await.unwrap().iter())
        .map(|checkpoint| checkpoint.number.get())
        .collect();
    assert_eq!(numbers, [1, 2, 3, 4, 5]);
}

#[tokio::test]
async fn a_space_without_checkpoints_lists_none() {
    let read = |_| async { Ok(None) };
    assert!(every_checkpoint(read).await.unwrap().is_empty());
}
