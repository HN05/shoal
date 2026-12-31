use serde_json::json;

use super::*;

fn space(extra: serde_json::Value) -> EntityView {
    let mut view = json!({
        "selector": "s3",
        "entity": {"kind": "space", "id": "three", "name": "three"},
    });
    let shown = view.as_object_mut().unwrap();
    shown.extend(extra.as_object().unwrap().clone());
    serde_json::from_value(view).unwrap()
}

#[test]
fn properties_and_one_line_sections_share_rows_and_contents_follow_under_their_names() {
    let view = space(json!({
        "fields": [{"property": "name", "value": {"type": "text", "value": "three"}}],
        "sections": [
            {"section": "progress", "shown": {"summary": {"kind": "text", "text": "Reviewing"}}},
            {"section": "blockers", "shown": {"summary": null}},
            {"section": "diff", "shown": {"unread": {"error": "the worktree is missing"}}},
            {"section": "log", "shown": {"content": {"section": "log", "entries": []}}},
        ],
    }));
    assert_eq!(
        member_lines(&view, Palette::stdout(true)),
        [
            "  name       three",
            "  /progress  Reviewing",
            "  /blockers  none",
            "  /diff      not read: the worktree is missing",
            "  /log",
            "    No log.",
        ]
    );
}

#[test]
fn a_block_starts_with_the_status_line_or_what_names_the_entity() {
    let palette = Palette::stdout(true);
    assert_eq!(heading(&space(json!({})), palette), "s3");
    let line = json!({"line": {
        "kind": "space", "name": "three", "worktree": true, "status": "working",
    }});
    assert_eq!(heading(&space(line), palette), "s3  three  working");
}

#[test]
fn an_entry_of_a_section_shows_under_its_whole_name() {
    let section: SectionView = serde_json::from_value(json!({
        "section": "files", "entry": "docs/notes.md",
        "shown": {"content": {"section": "files", "files": []}},
    }))
    .unwrap();
    assert_eq!(section_name(&section), "/files/docs/notes.md");
}

#[test]
fn an_entity_without_its_details_names_itself_and_says_why() {
    assert_eq!(
        unread_details(
            &space(json!({})),
            "its machine is offline",
            Palette::stdout(true)
        ),
        "s3  not read: its machine is offline"
    );
}

#[test]
fn a_long_diff_beside_others_names_the_view_that_pages_it() {
    let view = space(
        json!({"sections": [{"section": "diff", "shown": {"content": {
            "section": "diff", "files": [], "total": 2, "next": "src/a.rs",
        }}}]}),
    );
    assert_eq!(
        member_lines(&view, Palette::stdout(true)).last().unwrap(),
        "    0 of 2 files shown; more with shoal view s3/diff --after src/a.rs"
    );
}
