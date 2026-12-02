use super::*;

fn checkpoint(number: u64, expires_at: i64) -> Checkpoint {
    serde_json::from_value(serde_json::json!({
        "workspace_id": "work", "repository_id": "repo", "number": number,
        "cause": "manual", "branch": "topic", "head": "a".repeat(40),
        "commit": "a".repeat(40), "files_omitted": false, "created_at": 1,
        "expires_at": expires_at,
    }))
    .unwrap()
}

const NOW: UnixTime = UnixTime::from_seconds(100);

#[test]
fn a_checkpoint_is_kept_until_it_expires_or_while_its_workspace_pins_it() {
    let pinned = [CheckpointNumber::new(2)];
    assert!(kept(&checkpoint(1, 101), NOW, &pinned));
    assert!(!kept(&checkpoint(1, 100), NOW, &pinned));
    assert!(kept(&checkpoint(2, 50), NOW, &pinned));
}

#[test]
fn cleanup_forgets_what_nothing_owns_and_what_its_owner_no_longer_keeps() {
    let pinned = [CheckpointNumber::new(2)];
    assert!(forgotten(&checkpoint(1, 101), false, NOW, &pinned));
    assert!(forgotten(&checkpoint(1, 50), true, NOW, &pinned));
    assert!(!forgotten(&checkpoint(2, 50), true, NOW, &pinned));
    assert!(!forgotten(&checkpoint(1, 101), true, NOW, &pinned));
}
