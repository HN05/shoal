use super::*;

/// A change's record with each optional field present, and one without.
pub(super) fn records() -> Vec<StoredChange> {
    let made = UnixTime::from_seconds(1_795_721_037);
    vec![
        StoredChange {
            space_name: SpaceName::from("worker"),
            made_at: made,
            turn: Some(3),
            execution: Some(ExecutionId::from(
                "6d9b3c1e-8f2a-4b7e-9c1d-2a3b4c5d6e7f".to_owned(),
            )),
            commit: Some(CommitId::from("4b825dc642cb6eb9a060e54bf8d69288fbee4904")),
            path: "src/lib.rs".into(),
            blob: Some("e69de29bb2d1d6434b8b29ae775ad8c2e48c5391".into()),
            size: None,
            before: 4,
            added: 2,
            removed: 1,
            latest_path: "src/main.rs".into(),
            latest_blob: Some("5716ca5987cbf97d6bb54920bea6adde242d87e6".into()),
        },
        StoredChange {
            space_name: SpaceName::from("worker"),
            made_at: made,
            turn: None,
            execution: None,
            commit: None,
            path: "logo.png".into(),
            blob: None,
            size: Some(2048),
            before: 0,
            added: 0,
            removed: 0,
            latest_path: "logo.png".into(),
            latest_blob: None,
        },
    ]
}

#[test]
fn a_thread_s_changes_since_a_post_leave_out_those_made_before_it() {
    let at = UnixTime::from_seconds;
    let made = vec![(1, at(9)), (2, at(10)), (3, at(11))];
    assert_eq!(made_since(made.clone(), at(10)), [2, 3]);
    assert_eq!(made_before(made, at(10)), [1]);
}
