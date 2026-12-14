use quay_core::views::{
    Action,
    items::{ItemRow, ItemsView},
};

use super::list;
use crate::ui::Palette;

fn row(number: &str, title: &str, labels: &[&str], shoal: &[&str]) -> ItemRow {
    ItemRow {
        number: number.to_owned(),
        title: title.to_owned(),
        labels: labels.iter().map(|label| (*label).to_owned()).collect(),
        draft: false,
        shoal: shoal.iter().map(|does| (*does).to_owned()).collect(),
        actions: Vec::new(),
        start: None,
    }
}

fn view(issues: Vec<ItemRow>, prs: Vec<ItemRow>) -> ItemsView {
    ItemsView {
        repository: "acme".to_owned(),
        read: "Read 5m ago".to_owned(),
        error: None,
        stale: None,
        issues,
        prs,
        new_thread: Action::new("New thread", quay_core::Msg::ClosePalette),
    }
}

fn printed(view: &ItemsView, cursor: usize, columns: usize) -> (Vec<String>, usize) {
    let listed = list(view, cursor, Palette::default(), columns);
    let lines = (listed.lines.iter())
        .map(|line| line.to_string().trim_end().to_owned())
        .collect();
    (lines, listed.cursor_end)
}

#[test]
fn issues_and_prs_list_under_their_headings_with_the_cursor_s_row_marked() {
    let view = view(
        vec![row("#7", "New bug", &["bug"], &["Worked in Fix"])],
        vec![ItemRow {
            draft: true,
            ..row("#9", "Fix", &[], &[])
        }],
    );
    let (lines, cursor_end) = printed(&view, 1, 30);
    assert_eq!(
        lines,
        [
            "Issues",
            "  #7 New bug               bug",
            "    Worked in Fix",
            "",
            "PRs",
            "▌ #9 Fix                 draft",
        ]
    );
    assert_eq!(cursor_end, 6);
}

#[test]
fn a_list_says_why_it_may_be_wrong_and_what_holds_nothing() {
    let view = ItemsView {
        error: Some("no user_token".to_owned()),
        stale: Some("Last current 5m ago".to_owned()),
        ..view(Vec::new(), Vec::new())
    };
    let (lines, _) = printed(&view, 0, 40);
    assert_eq!(
        lines,
        [
            "✗ no user_token",
            "Last current 5m ago",
            "",
            "Issues",
            "  None open",
            "",
            "PRs",
            "  None open",
        ]
    );
}

#[test]
fn a_long_title_gives_way_to_the_labels() {
    let view = view(
        vec![row("#7", "A title that is far too long", &["bug"], &[])],
        Vec::new(),
    );
    let (lines, _) = printed(&view, 9, 24);
    assert_eq!(lines[1], "  #7 A title that …  bug");
}
