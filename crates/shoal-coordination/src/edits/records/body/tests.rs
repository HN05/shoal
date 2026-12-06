use proptest::{collection::vec, option, prelude::*};
use shoal_protocol::code::Lines;

use super::*;

/// The entries the migration sample's rows become: a command's two hunks
/// in one file for a thread with a binary file of someone else's, and a
/// call without its turn that changed a text, a generated and a large file.
pub(in crate::edits) fn samples() -> Vec<StoredEntry> {
    vec![
        StoredEntry {
            turn: Some(3),
            execution: Some(ExecutionId::from(
                "6d9b3c1e-8f2a-4b7e-9c1d-2a3b4c5d6e7f".to_owned(),
            )),
            commit: Some(CommitId::from("4b825dc642cb6eb9a060e54bf8d69288fbee4904")),
            files: vec![
                StoredFile {
                    path: "src/lib.rs".into(),
                    kind: EditKind::Text,
                    size: None,
                    blob: Some("e69de29bb2d1d6434b8b29ae775ad8c2e48c5391".into()),
                    edits: vec![
                        StoredEdit {
                            number: 1,
                            author: EditAuthor::Agent,
                            thread: Some(1),
                            hunk: Some(Hunk {
                                before: 4,
                                lines: Lines { start: 5, end: 7 },
                                removed: vec!["fn old() {}".into()],
                                added: vec!["fn new() {}".into(), String::new()],
                            }),
                        },
                        StoredEdit {
                            number: 2,
                            author: EditAuthor::Mixed,
                            thread: Some(1),
                            hunk: Some(Hunk {
                                before: 9,
                                lines: Lines { start: 10, end: 10 },
                                removed: vec!["// gone".into()],
                                added: Vec::new(),
                            }),
                        },
                    ],
                },
                StoredFile {
                    path: "logo.png".into(),
                    kind: EditKind::Binary,
                    size: Some(2048),
                    blob: None,
                    edits: vec![StoredEdit {
                        number: 3,
                        author: EditAuthor::Others,
                        thread: None,
                        hunk: None,
                    }],
                },
            ],
        },
        StoredEntry {
            turn: None,
            execution: None,
            commit: None,
            files: vec![
                StoredFile {
                    path: "src/lib.rs".into(),
                    kind: EditKind::Text,
                    size: None,
                    blob: Some("5716ca5987cbf97d6bb54920bea6adde242d87e6".into()),
                    edits: vec![StoredEdit {
                        number: 4,
                        author: EditAuthor::Agent,
                        thread: None,
                        hunk: Some(Hunk {
                            before: 0,
                            lines: Lines { start: 0, end: 1 },
                            removed: Vec::new(),
                            added: vec!["//! A library.".into()],
                        }),
                    }],
                },
                file_without_hunks("Cargo.lock", EditKind::Generated, 1024, 5),
                file_without_hunks("model.bin", EditKind::Large, 50_000_000, 6),
            ],
        },
    ]
}

/// The agent's edit `number` of the file at `path`, which has no hunks.
fn file_without_hunks(path: &str, kind: EditKind, size: u64, number: u32) -> StoredFile {
    StoredFile {
        path: path.into(),
        kind,
        size: Some(size),
        blob: None,
        edits: vec![StoredEdit {
            number,
            author: EditAuthor::Agent,
            thread: None,
            hunk: None,
        }],
    }
}

fn new(author: EditAuthor, path: &str, blob: Option<&str>) -> NewEdit {
    NewEdit {
        author,
        kind: EditKind::Text,
        path: path.into(),
        hunk: Some(Hunk::created("line\n")),
        blob: blob.map(str::to_owned),
        size: None,
    }
}

#[test]
fn an_entry_groups_a_call_s_edits_by_file_and_version_in_number_order() {
    let edits = [
        new(EditAuthor::Others, "a.rs", Some("1")),
        new(EditAuthor::Agent, "a.rs", Some("1")),
        new(EditAuthor::Agent, "a.rs", Some("2")),
        new(EditAuthor::Mixed, "b.rs", Some("3")),
    ];
    let entry = StoredEntry::of(None, None, None, &edits, 7, Some(4));
    let files: Vec<_> = (entry.files.iter())
        .map(|file| {
            let edits = file.edits.iter().map(|edit| (edit.number, edit.thread));
            (file.path.as_str(), edits.collect::<Vec<_>>())
        })
        .collect();
    assert_eq!(
        files,
        [
            ("a.rs", vec![(7, None), (8, Some(4))]),
            ("a.rs", vec![(9, Some(4))]),
            ("b.rs", vec![(10, Some(4))]),
        ]
    );
}

#[test]
fn a_header_names_the_thread_only_when_every_edit_is_for_it() {
    let agent = [new(EditAuthor::Agent, "a.rs", None)];
    let both = [
        new(EditAuthor::Agent, "a.rs", None),
        new(EditAuthor::Others, "b.rs", None),
    ];
    let thread = |edits: &[NewEdit]| {
        let entry = StoredEntry::of(None, None, None, edits, 1, Some(4));
        (entry.thread(), entry.header_thread())
    };
    assert_eq!(thread(&agent), (Some(4), Some(4)));
    assert_eq!(thread(&both), (Some(4), None));
}

#[test]
fn a_call_s_edits_split_into_entries_only_where_their_lines_outgrow_one() {
    // Each edit encodes to at most 269 bytes: its fields, its path, `a.rs`,
    // and its line, `line`, with its length.
    let edits: Vec<NewEdit> = (0..5)
        .map(|_| new(EditAuthor::Agent, "a.rs", None))
        .collect();
    let sizes = |most| {
        parts(&edits, most)
            .iter()
            .map(|part| part.len())
            .collect::<Vec<_>>()
    };
    assert_eq!(sizes(ENTRY_BYTES), [5]);
    assert_eq!(sizes(3 * 269 - 1), [2, 2, 1]);
    assert_eq!(sizes(1), [1, 1, 1, 1, 1]);
}

#[test]
fn an_empty_line_counts_toward_an_entry_s_size() {
    // Each edit's thousand empty lines take their lengths' 5000 bytes.
    let mut empty = new(EditAuthor::Agent, "a.rs", None);
    empty.hunk = Some(Hunk::created(&"\n".repeat(1000)));
    let edits = [empty.clone(), empty];
    assert_eq!(parts(&edits, 10_000).len(), 2);
}

/// The most bytes MessagePack spends on an entry beside its files: the
/// call's fields, with the longest values they take.
const CALL_OVERHEAD: usize = 256;

fn line() -> impl Strategy<Value = String> {
    prop_oneof![Just(String::new()), "[a-z ]{1,40}", "[a-z]{250,300}"]
}

fn hunk() -> impl Strategy<Value = Hunk> {
    let lines = (any::<u32>(), any::<u32>()).prop_map(|(start, end)| Lines { start, end });
    (any::<u32>(), lines, vec(line(), 0..6), vec(line(), 0..6)).prop_map(
        |(before, lines, removed, added)| Hunk {
            before,
            lines,
            removed,
            added,
        },
    )
}

/// An edit of one of a few files, so a call's edits share some.
fn new_edit() -> impl Strategy<Value = NewEdit> {
    let author = prop_oneof![
        Just(EditAuthor::Agent),
        Just(EditAuthor::Mixed),
        Just(EditAuthor::Others)
    ];
    let kind = prop_oneof![
        Just(EditKind::Text),
        Just(EditKind::Generated),
        Just(EditKind::Binary),
        Just(EditKind::Large)
    ];
    let path = prop_oneof![Just("a.rs".to_owned()), "[a-z/]{1,300}"];
    let blob = prop_oneof![Just("1".repeat(40)), "[0-9a-f]{64}"];
    (
        (author, kind, path),
        option::of(hunk()),
        option::of(blob),
        option::of(any::<u64>()),
    )
        .prop_map(|((author, kind, path), hunk, blob, size)| NewEdit {
            author,
            kind,
            path,
            hunk,
            blob,
            size,
        })
}

proptest! {
    #![proptest_config(shoal_core::test_support::properties::config())]

    #[test]
    fn parts_keep_every_edit_in_order_and_outgrow_the_bound_only_alone(
        edits in vec(new_edit(), 0..12),
        most in 0usize..4000,
    ) {
        let parts = parts(&edits, most);
        let joined: Vec<&NewEdit> = parts.iter().flat_map(|part| part.iter()).collect();
        prop_assert_eq!(joined.len(), edits.len());
        prop_assert!(joined.iter().zip(&edits).all(|(part, edit)| std::ptr::eq(*part, edit)));
        for part in parts {
            let held: usize = part.iter().map(bytes).sum();
            prop_assert!(part.len() == 1 || held <= most, "{} edits of {held} bytes", part.len());
        }
    }

    #[test]
    fn an_entry_encodes_to_no_more_than_its_edits_bound(
        edits in vec(new_edit(), 1..12),
        turn in any::<i64>(),
        thread in option::of(any::<i64>()),
    ) {
        let execution = ExecutionId::from("6d9b3c1e-8f2a-4b7e-9c1d-2a3b4c5d6e7f".to_owned());
        let commit = CommitId::from("f".repeat(64).as_str());
        let entry = StoredEntry::of(Some(turn), Some(execution), Some(commit), &edits, u32::MAX - 12, thread);
        let length = shoal_store::log::packed_length(&entry).unwrap();
        let bound = CALL_OVERHEAD + edits.iter().map(bytes).sum::<usize>();
        prop_assert!(length <= bound, "{length} bytes, bound {bound}");
    }
}
