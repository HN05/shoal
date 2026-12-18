use shoal_ids::space_ids::SpaceId;

use super::*;
use crate::code::Lines;

pub(super) fn edit(path: &str, kind: EditKind, added: u32, removed: u32) -> Edit {
    let at = CodeAt {
        path: path.into(),
        lines: Some(Lines {
            start: 0,
            end: added,
        }),
        blob: None,
    };
    Edit {
        number: 1,
        space: ThreadSpace {
            id: SpaceId::from("space"),
            name: None,
            number: Some(SpaceNumber::from(3)),
        },
        author: EditAuthor::Agent,
        kind,
        made_at: crate::time::UnixTime::from_seconds(0),
        turn: None,
        execution: None,
        thread: None,
        commit: None,
        original: at.clone(),
        latest: at,
        state: CodeState::Unchanged,
        added,
        removed,
        size: None,
    }
}

#[test]
fn a_size_counts_the_files_and_lines_of_hunks_only() {
    let edits = [
        edit("a.rs", EditKind::Text, 30, 2),
        edit("a.rs", EditKind::Text, 10, 10),
        edit("b.rs", EditKind::Text, 0, 0),
        edit("Cargo.lock", EditKind::Generated, 0, 0),
    ];
    let size = EditSize::of(&edits);
    assert_eq!(size.to_string(), "2 files changed, +40 −12");
}

#[test]
fn an_edit_is_named_in_its_own_space_by_its_number_alone() {
    let edit = edit("a.rs", EditKind::Text, 1, 0);
    assert_eq!(edit.label(Some(SpaceNumber::from(3))), "1");
    assert_eq!(edit.label(Some(SpaceNumber::from(4))), "3.1");
    let own: EditNumber = "12".parse().unwrap();
    let resolved = own.resolve(Some(SpaceNumber::from(5))).unwrap();
    assert_eq!(resolved, (SpaceNumber::from(5), 12));
    assert!(own.resolve(None).is_err());
    let full: EditNumber = "3.12".parse().unwrap();
    assert_eq!(full.resolve(None).unwrap(), (SpaceNumber::from(3), 12));
}

#[test]
fn a_post_s_diff_stops_at_a_snippet_s_length_and_keeps_its_counts() {
    let added: Vec<String> = (0..1000).map(|line| format!("line {line}")).collect();
    let diff = EditDiff {
        edit: edit("big.rs", EditKind::Text, 1000, 0),
        before: 0,
        removed_lines: Vec::new(),
        added_lines: added,
        cut: false,
    };
    let cut = diff.cut_to_snippet();
    assert!(cut.cut);
    assert!(cut.added_lines.join("\n").len() <= crate::code::MAX_SNIPPET_LEN);
    let patch = cut.patch().unwrap();
    assert!(
        patch.starts_with("@@ -0,0 +1,1000 @@\n+line 0\n"),
        "{patch}"
    );
    assert!(patch.ends_with("…\n"), "{patch}");
}

#[test]
fn a_reading_of_many_large_edits_comes_in_pages_that_each_fit_a_frame() {
    let line = "x".repeat(200);
    let diffs: Vec<EditDiff> = (0..400)
        .map(|number| EditDiff {
            edit: Edit {
                number,
                ..edit("big.rs", EditKind::Text, 1000, 0)
            },
            before: 0,
            removed_lines: Vec::new(),
            added_lines: vec![line.clone(); 1000],
            cut: false,
        })
        .map(EditDiff::cut_to_page)
        .collect();
    let pages = crate::protocol::Body::EditDiffs(diffs).pages().unwrap();
    assert!(pages.len() > 1);
    for page in &pages {
        let json = serde_json::to_vec(page).unwrap();
        assert!(json.len() <= crate::protocol::MAX_FRAME, "{}", json.len());
    }
}

#[test]
fn left_out_holds_its_files_and_what_its_directories_contain() {
    let left_out = LeftOut {
        cache_dirs: vec!["target-opt1".to_owned()],
        large_files: vec!["data/dump".to_owned()],
    };
    let held = [
        "target-opt1/debug/app",
        "data/dump",
        "target-opt1",
        "target-opt10/app",
        "data/dump2",
    ]
    .map(|path| left_out.holds(path));
    assert_eq!(held, [true, true, false, false, false]);
}
