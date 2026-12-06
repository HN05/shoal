use proptest::{collection::vec, option, prelude::*};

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
    // Each row encodes to at most 271 bytes: its fields, its path, `lib.rs`,
    // and its line, `line`, with its length.
    let rows = (1..=5).map(|number| row(i64::from(number), "work", number, 10, None));
    assert_eq!(
        ids(groups(rows.collect(), 3 * 271 - 1)),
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

/// The most bytes MessagePack spends on an entry beside its files: the
/// call's fields, with the longest values they take.
const CALL_OVERHEAD: usize = 256;

fn line() -> impl Strategy<Value = String> {
    prop_oneof![Just(String::new()), "[a-z ]{1,40}", "[a-z]{250,300}"]
}

/// An edit of one tool call, of one of a few files, numbered and given
/// an ID by its place among the call's.
fn call_row() -> impl Strategy<Value = Row> {
    let author = prop_oneof![Just("agent"), Just("mixed"), Just("others")];
    let kind = prop_oneof![
        Just("text"),
        Just("generated"),
        Just("binary"),
        Just("large")
    ];
    let path = prop_oneof![Just("a.rs".to_owned()), "[a-z/]{1,300}"];
    let blob = prop_oneof![Just("1".repeat(40)), "[0-9a-f]{64}"];
    let lines = option::of((any::<u32>(), any::<u32>()));
    (
        (
            author,
            kind,
            path,
            option::of(blob),
            option::of(any::<u64>()),
        ),
        (lines, any::<u32>(), vec(line(), 0..6), vec(line(), 0..6)),
    )
        .prop_map(
            |((author, kind, path, blob, size), (lines, before, removed, added))| {
                let mut row = row(0, "work", 0, 10, Some(i64::MAX));
                (row.author, row.kind, row.lines) = (author.into(), kind.into(), lines);
                (row.removed, row.added) = (removed, added);
                row.record.execution = Some("6d9b3c1e-8f2a-4b7e-9c1d-2a3b4c5d6e7f".into());
                row.record.commit = Some("f".repeat(64));
                (row.record.turn, row.record.before) = (Some(i64::MIN), before);
                (row.record.path, row.record.blob, row.record.size) = (path, blob, size);
                row
            },
        )
}

/// The edits of one tool call, in order.
fn call_rows() -> impl Strategy<Value = Vec<Row>> {
    vec(call_row(), 0..12).prop_map(|rows| {
        let numbered = (u32::MAX - 12..).zip(rows);
        let rows = numbered.map(|(number, row)| Row {
            id: i64::from(number),
            number,
            ..row
        });
        rows.collect()
    })
}

proptest! {
    #![proptest_config(shoal_core::test_support::properties::config())]

    #[test]
    fn groups_keep_every_row_in_order_and_outgrow_the_bound_only_alone(
        rows in call_rows(),
        most in 0usize..4000,
    ) {
        let order: Vec<i64> = rows.iter().map(|row| row.id).collect();
        let groups = groups(rows, most);
        for group in &groups {
            let held: usize = group.iter().map(bytes).sum();
            prop_assert!(group.len() == 1 || held <= most, "{} rows of {held} bytes", group.len());
        }
        prop_assert_eq!(ids(groups).concat(), order);
    }

    #[test]
    fn an_entry_s_body_encodes_to_no_more_than_its_rows_bound(rows in call_rows()) {
        prop_assume!(!rows.is_empty());
        let length = shoal_store::log::packed_length(&body(&rows)).unwrap();
        let bound = CALL_OVERHEAD + rows.iter().map(bytes).sum::<usize>();
        prop_assert!(length <= bound, "{length} bytes, bound {bound}");
    }
}
