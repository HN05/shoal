use super::*;

/// The chat `3 talk`, reading the worktrees `reads` lists.
fn reader(reads: serde_json::Value) -> Reads {
    let reader = serde_json::from_value(serde_json::json!({
        "id": "talk", "number": 3, "name": "talk", "repository_id": "repo",
        "space_state": {"presence": {"state": "ready"}, "agent": {"state": "none"},
            "work": {"blocked": false}, "retention": []},
        "workdir": {"kind": "checkout", "path": "/repo"},
        "started_at": 1,
        "reads": reads,
    }))
    .unwrap();
    Reads { reader }
}

#[test]
fn a_reader_lists_each_worktree_it_reads_with_its_path() {
    let reads = reader(serde_json::json!([
        {"id": "a", "number": 7, "name": "fix", "path": "/work/fix"},
        {"id": "b", "number": 9, "name": "docs", "path": "/work/docs"},
    ]));
    assert_eq!(
        text(&reads),
        "Space s3 talk reads:\n  s7 fix at /work/fix\n  s9 docs at /work/docs"
    );
}

#[test]
fn a_reader_of_nothing_says_so() {
    let text = text(&reader(serde_json::json!([])));
    assert!(text.contains("3 talk reads no"), "{text}");
}
