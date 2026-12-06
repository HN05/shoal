use super::*;

/// The edit `id`, numbered `number` in the space `space`, made at `at`
/// for `thread`.
fn row(id: i64, space: &str, number: u32, at: i64, thread: Option<i64>) -> Row {
    Row {
        id,
        space: SpaceId::from(space),
        number,
        repository: RepositoryId::from("repo"),
        author: "agent".into(),
        kind: "text".into(),
        thread,
        lines: Some((0, 1)),
        latest_lines: Some((0, 1)),
        state: "unchanged".into(),
        removed: Vec::new(),
        added: vec!["line".into()],
        record: Kept {
            made_at: at,
            turn: Some(1),
            execution: Some("run".into()),
            commit: None,
            path: "lib.rs".into(),
            blob: None,
            size: None,
            before: 0,
            latest_path: "lib.rs".into(),
            latest_blob: None,
        },
    }
}

fn ids(groups: Vec<Vec<Row>>) -> Vec<Vec<i64>> {
    (groups.into_iter())
        .map(|group| group.into_iter().map(|row| row.id).collect())
        .collect()
}

#[test]
fn a_tool_call_s_edits_make_one_entry() {
    let rows = vec![
        row(1, "work", 1, 10, None),
        row(2, "work", 2, 10, Some(4)),
        row(3, "other", 1, 10, None),
        row(4, "work", 3, 10, None),
        row(5, "work", 4, 11, None),
    ];
    assert_eq!(
        ids(groups(rows, ENTRY_BYTES)),
        [vec![1, 2], vec![3], vec![4], vec![5]]
    );
}

#[test]
fn another_thread_or_a_gap_in_numbers_starts_another_entry() {
    let rows = vec![
        row(1, "work", 1, 10, Some(4)),
        row(2, "work", 2, 10, Some(5)),
        row(3, "work", 4, 10, Some(5)),
    ];
    assert_eq!(ids(groups(rows, ENTRY_BYTES)), [vec![1], vec![2], vec![3]]);
}

#[test]
fn lines_that_outgrow_an_entry_start_another() {
    // Each row encodes to at most 143 bytes: its fields, its path, `lib.rs`,
    // and its line, `line`, with its length.
    let rows = (1..=5).map(|number| row(i64::from(number), "work", number, 10, None));
    assert_eq!(
        ids(groups(rows.collect(), 3 * 143 - 1)),
        [vec![1, 2], vec![3, 4], vec![5]]
    );
}

#[test]
fn only_an_edit_following_moved_keeps_a_state_record() {
    let mut followed = row(1, "work", 1, 10, None);
    followed.latest_lines = Some((3, 4));
    followed.record.latest_path = "main.rs".into();
    assert_eq!(moved_state(&row(1, "work", 1, 10, None)), None);
    assert_eq!(
        moved_state(&followed),
        Some(json!({
            "author": "agent",
            "latest": {"path": "main.rs", "lines": {"start": 3, "end": 4}},
            "state": "unchanged",
        }))
    );
}

#[test]
fn an_index_row_names_each_version_its_entry_made_once() {
    let rows: Vec<Row> = (1..=3)
        .zip(["a", "b", "a"])
        .map(|(number, blob)| {
            let mut row = row(i64::from(number), "work", number, 10, None);
            row.record.blob = Some(blob.into());
            row
        })
        .collect();
    assert_eq!(index_record(&rows), json!({"blobs": ["a", "b"]}));
    assert_eq!(index_record(&[row(1, "work", 1, 10, None)]), json!({}));
}
