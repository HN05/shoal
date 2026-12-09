use super::*;

/// The chat `3 talk`, reading the worktrees `reads` lists.
fn reader(reads: serde_json::Value) -> Reads {
    let reader = serde_json::from_value(serde_json::json!({
        "id": "talk", "number": 3, "name": "talk", "repository_id": "repo",
        "space_state": {"presence": {"state": "ready"}, "agent": {"state": "none"},
            "work": {"blocked": false}, "retention": []},
        "workdir": {"kind": "checkout", "path": "/repo"},
        "started_at": 1,
        "accesses": reads,
    }))
    .unwrap();
    Reads { reader }
}

#[test]
fn a_reader_lists_each_worktree_it_reads_with_its_path() {
    let writer =
        |id: &str, number: u32| serde_json::json!([{"id": id, "number": number, "name": id}]);
    let reads = reader(serde_json::json!([
        {"worktree": {"id": "a", "number": 2, "path": "/work/fix"}, "access": "read",
            "writers": writer("fix", 7)},
        {"worktree": {"id": "b", "number": 5, "path": "/work/docs"}, "access": "read",
            "writers": writer("docs", 9)},
        {"worktree": {"id": "own", "number": 6, "path": "/work/talk"}, "access": "write",
            "hold": true},
    ]));
    assert_eq!(
        text(&reads),
        "Space s3 talk reads:\n  worktree 2 at /work/fix, of s7 fix\n  worktree 5 at /work/docs, \
         of s9 docs"
    );
}

#[test]
fn a_reader_of_nothing_says_so() {
    let text = text(&reader(serde_json::json!([])));
    assert!(text.contains("3 talk reads no"), "{text}");
}
