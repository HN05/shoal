use quay_core::views::panel::{Content, DiffFile, DiffLine, DiffView, Hunk, LineKind, Loadable};

use ratatui::text::Line;

use super::{Shown, diff, shown};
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
        printed(diff::lines(&view, Palette::default(), 40)),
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
    let shown = printed(diff::lines(&view, Palette::default(), 12));
    assert_eq!(shown[2], "  1 + 01234…");
}

#[test]
fn a_changed_line_fills_the_columns_where_the_terminal_gives_a_fill() {
    let view = DiffView {
        summary: String::new(),
        files: vec![DiffFile {
            path: "a".to_owned(),
            hunks: vec![Hunk {
                header: "@@".to_owned(),
                lines: vec![
                    line(LineKind::Context, Some(1), Some(1), "kept"),
                    line(LineKind::Added, None, Some(2), "new"),
                ],
            }],
            ..DiffFile::default()
        }],
    };
    let palette = Palette::over(Some((0, 0, 0)));
    let lines = diff::lines(&view, palette, 12);
    assert_eq!(printed(lines.clone())[3], "  2 + new   ");
    let fills = |line: &Line| line.spans.iter().all(|span| span.style.bg == palette.added);
    assert!(fills(&lines[3]) && !fills(&lines[2]), "{:?}", lines[3]);
}

#[test]
fn a_tab_tells_reading_from_failing_and_from_holding_nothing() {
    let shown = |content| printed(shown(&content, 0, Palette::default(), 40).lines).join("\n");
    let reading = shown(Content::Diff(Loadable::Loading));
    assert!(reading.contains("Reading"), "{reading}");
    let failed = shown(Content::Diff(Loadable::Failed("offline".to_owned())));
    assert!(failed.contains("✗ offline"), "{failed}");
    let empty = shown(Content::Diff(Loadable::Loaded(DiffView::default())));
    assert!(empty.contains("No changes"), "{empty}");
    let unavailable = shown(Content::Unavailable("The space has no worktree".to_owned()));
    assert!(unavailable.contains("no worktree"), "{unavailable}");
}

/// Cards of three lines each, the last of them blank, with the cursor on
/// the one at `cursor`.
fn cards(count: usize, cursor: usize) -> Shown {
    let card = |index: usize| {
        let title = Line::raw(format!("card {index}"));
        vec![title, Line::raw("about"), Line::default()]
    };
    Shown::cards((0..count).map(card), cursor)
}

#[test]
fn a_tab_of_cards_shows_the_one_the_cursor_is_on() {
    let below = cards(5, 2);
    assert_eq!(below.marked, Some(6..8));
    assert_eq!(below.first(0, 6), 2);
    assert_eq!(cards(5, 0).first(2, 6), 0);
}

#[test]
fn a_tab_of_cards_stays_where_it_is_while_the_cursor_s_card_shows() {
    assert_eq!(cards(5, 1).first(2, 6), 2);
}

#[test]
fn a_card_taller_than_the_view_scrolls_from_its_start_to_its_end() {
    let tall = cards(5, 2);
    assert_eq!(tall.first(0, 1), 6);
    assert_eq!((tall.first(7, 1), tall.first(usize::MAX, 1)), (7, 7));
}

#[test]
fn a_tab_without_rows_shows_from_where_it_is_scrolled() {
    let plain = Shown::plain(vec![Line::default(); 10]);
    assert_eq!((plain.first(3, 4), plain.first(usize::MAX, 4)), (3, 6));
}
