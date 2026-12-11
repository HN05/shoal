use quay_core::views::panel::{Content, DiffFile, DiffLine, DiffView, Hunk, LineKind, Loadable};

use super::{diff, lines};
use crate::ui::Palette;

fn line(kind: LineKind, old: Option<u32>, new: Option<u32>, text: &str) -> DiffLine {
    DiffLine {
        kind,
        old,
        new,
        text: text.to_owned(),
    }
}

fn printed(lines: Vec<ratatui::text::Line<'static>>) -> Vec<String> {
    lines.iter().map(ToString::to_string).collect()
}

#[test]
fn a_diff_numbers_each_line_in_the_file_it_is_in() {
    let view = DiffView {
        summary: String::new(),
        files: vec![DiffFile {
            path: "src/a.rs".to_owned(),
            old_path: Some("src/b.rs".to_owned()),
            added: 1,
            removed: 1,
            binary: false,
            hunks: vec![Hunk {
                header: "@@ -9,2 +9,2 @@".to_owned(),
                lines: vec![
                    line(LineKind::Context, Some(9), Some(9), "fn a() {"),
                    line(LineKind::Removed, Some(10), None, "\told();"),
                    line(LineKind::Added, None, Some(10), "new();"),
                ],
            }],
        }],
    };
    assert_eq!(
        printed(diff::lines(&view, 40)),
        [
            "• src/b.rs → src/a.rs +1 −1",
            "  @@ -9,2 +9,2 @@",
            "   9   fn a() {",
            "  10 -     old();",
            "  10 + new();",
        ]
    );
}

#[test]
fn a_diff_line_is_cut_to_the_columns() {
    let view = DiffView {
        summary: String::new(),
        files: vec![DiffFile {
            path: "a".to_owned(),
            hunks: vec![Hunk {
                header: "@@".to_owned(),
                lines: vec![line(LineKind::Added, None, Some(1), "0123456789")],
            }],
            ..DiffFile::default()
        }],
    };
    let shown = printed(diff::lines(&view, 12));
    assert_eq!(shown[2], "  1 + 01234…");
}

#[test]
fn a_tab_tells_reading_from_failing_and_from_holding_nothing() {
    let shown = |content| printed(lines(&content, 0, Palette::default(), 40)).join("\n");
    let reading = shown(Content::Diff(Loadable::Loading));
    assert!(reading.contains("Reading"), "{reading}");
    let failed = shown(Content::Diff(Loadable::Failed("offline".to_owned())));
    assert!(failed.contains("✗ offline"), "{failed}");
    let empty = shown(Content::Diff(Loadable::Loaded(DiffView::default())));
    assert!(empty.contains("No changes"), "{empty}");
    let unavailable = shown(Content::Unavailable("The space has no worktree".to_owned()));
    assert!(unavailable.contains("no worktree"), "{unavailable}");
}
