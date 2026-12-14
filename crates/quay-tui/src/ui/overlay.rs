pub mod alerts;
pub mod removal;
pub mod requests;
pub mod settings;

use quay_core::views::palette::{Palette, PaletteItem};
use ratatui::{
    Frame,
    layout::{Position, Rect},
    style::Style,
    text::{Line, Span},
    widgets::{Block, BorderType, Clear, Paragraph},
};
use unicode_width::UnicodeWidthStr as _;

use super::{text, theme};

/// What each key does, by where it acts.
const SHORTCUTS: &[(&str, &[(&str, &str)])] = &[
    (
        "Thread, normal mode",
        &[
            (
                "i",
                "write: a message, an answer, or in place of an approval",
            ),
            ("j k", "scroll a line"),
            ("ctrl+d ctrl+u", "scroll half a page"),
            ("gg G", "go to the start, or the end"),
            ("k at the start", "read earlier in the agent's session"),
            ("gt gT", "show the next tab, or the one before"),
            (
                "enter y n",
                "confirm, approve or deny the approval that waits",
            ),
            ("enter 1-9", "pick what a question offers"),
            ("d p", "show the diff, or the PRs"),
            ("t", "show the agent's terminal; ctrl+\\ returns"),
            (
                "s r",
                "interrupt the agent's turn, or resume a stopped agent",
            ),
            ("h", "go to the threads"),
            ("esc", "return to the session's tab"),
        ],
    ),
    (
        "Thread, insert mode",
        &[
            ("enter", "send"),
            ("ctrl+j", "start a new line"),
            ("ctrl+w ctrl+u", "delete a word, or to the line's start"),
            ("esc", "return to normal mode"),
        ],
    ),
    (
        "Diff, files, previews and PRs",
        &[
            ("j k", "scroll, or move among what opens"),
            ("enter", "open the PR or the preview"),
            ("gt gT", "show the next tab, or the one before"),
            ("r", "read it again"),
            ("esc", "return to the thread"),
        ],
    ),
    (
        "Threads",
        &[
            ("j k", "move"),
            ("gg G", "go to the first, or the last"),
            ("l", "open the thread, or fold the project"),
            ("n", "draft a new thread in the project"),
            ("o", "show the project's open issues and PRs"),
            ("D", "remove the thread, once confirmed, as in a thread"),
            ("/", "filter the threads"),
        ],
    ),
    (
        "A project's issues and PRs",
        &[
            ("j k", "move"),
            ("enter", "go to the thread that works the item"),
            ("o", "open the item on its forge"),
            ("s", "draft a thread that starts on the item"),
        ],
    ),
    (
        "Anywhere",
        &[
            (":", "open the command palette, as ctrl+p does while typing"),
            ("ctrl+t", "show every step of the plan"),
            ("shift+tab", "show the next tab"),
            ("ctrl+b", "show or hide the threads"),
            ("ctrl+r", "decide a request that no thread shows"),
            ("ctrl+n", "read the alerts, and mark them read"),
            ("ctrl+y", "copy what a notice kept of what you wrote"),
            ("q", "quit, as ctrl+c does while typing nothing"),
        ],
    ),
];

/// Draw the palette over the middle of `area`.
pub fn palette(frame: &mut Frame, area: Rect, palette: &Palette, colours: theme::Palette) {
    let width = 72.min(area.width.saturating_sub(4)) as usize;
    let mut lines = Vec::new();
    let mut selected_line = 0;
    for group in &palette.groups {
        lines.push(Line::default());
        lines.push(Line::styled(
            format!("  {}", group.title),
            theme::dim().patch(theme::bold()),
        ));
        for item in &group.items {
            if item.selected {
                selected_line = lines.len();
            }
            lines.push(palette_item(item, colours, width));
        }
    }
    if lines.is_empty() {
        lines.extend([
            Line::default(),
            Line::styled("  Nothing matches", theme::dim()),
        ]);
    }
    let inner = panel(frame, area, width as u16, lines.len() as u16 + 1, colours);
    let query = match palette.query.is_empty() {
        true => Span::styled("Search commands and threads", theme::dim()),
        false => Span::raw(palette.query.clone()),
    };
    let head = Rect { height: 1, ..inner };
    frame.render_widget(titled(vec![Span::raw("  "), query], "esc", width), head);
    let cursor = inner.x + 2 + palette.query.width() as u16;
    frame.set_cursor_position(Position::new(cursor.min(inner.right()), inner.y));
    let list = Rect {
        y: inner.y + 1,
        height: inner.height.saturating_sub(1),
        ..inner
    };
    let first = (selected_line + 1).saturating_sub(list.height as usize);
    let shown: Vec<_> = (lines.into_iter().skip(first))
        .take(list.height as usize)
        .collect();
    frame.render_widget(Paragraph::new(shown), list);
}

/// An item's row, `columns` wide: its title, and what tells it apart at
/// the right. The selected one is filled after a bar.
fn palette_item(item: &PaletteItem, colours: theme::Palette, columns: usize) -> Line<'static> {
    let subtitle = item.subtitle.clone().unwrap_or_default();
    let room = columns.saturating_sub(4 + subtitle.width() + 2);
    let title = text::truncate(&item.title, room);
    let gap = columns.saturating_sub(2 + title.width() + subtitle.width() + 2);
    let row = Line::from(vec![
        match item.selected {
            true => Span::styled("▌ ", theme::accent()),
            false => Span::raw("  "),
        },
        Span::raw(title),
        Span::raw(" ".repeat(gap)),
        Span::styled(subtitle, theme::dim()),
        Span::raw("  "),
    ]);
    match (item.selected, colours.highlight) {
        (true, Some(highlight)) => row.patch_style(Style::new().bg(highlight)),
        (true, None) => row.patch_style(theme::bold()),
        (false, _) => row,
    }
}

/// Draw what each key does over the middle of `area`, from line `scroll`
/// or the last that still fills it, and return how many lines lie below
/// what shows from the start.
pub fn help(frame: &mut Frame, area: Rect, scroll: usize, colours: theme::Palette) -> usize {
    let width = 76.min(area.width.saturating_sub(4)) as usize;
    let lines = shortcuts();
    let inner = panel(frame, area, width as u16, lines.len() as u16 + 1, colours);
    let list = Rect {
        y: inner.y + 1,
        height: inner.height.saturating_sub(1),
        ..inner
    };
    let hidden = lines.len().saturating_sub(list.height as usize);
    let title = vec![Span::styled("  Shortcuts", theme::bold())];
    let hint = match hidden {
        0 => "esc closes",
        _ => "j k scroll · esc closes",
    };
    let head = Rect { height: 1, ..inner };
    frame.render_widget(titled(title, hint, width), head);
    let shown: Vec<_> = (lines.into_iter().skip(scroll.min(hidden)))
        .take(list.height as usize)
        .collect();
    frame.render_widget(Paragraph::new(shown), list);
    hidden
}

/// What each key does, a line each under its place's.
fn shortcuts() -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    for (place, keys) in SHORTCUTS {
        lines.push(Line::default());
        lines.push(Line::styled(
            format!("  {place}"),
            theme::dim().patch(theme::bold()),
        ));
        for (key, does) in *keys {
            lines.push(Line::from(vec![
                Span::raw(format!("  {key:<15}")),
                Span::styled(*does, theme::dim()),
            ]));
        }
    }
    lines
}

/// A panel's first line, `columns` wide: `title`, and `hint` at its right.
fn titled(mut title: Vec<Span<'static>>, hint: &'static str, columns: usize) -> Line<'static> {
    let gap = columns.saturating_sub(text::width(&title) + hint.width() + 2);
    title.push(Span::raw(" ".repeat(gap)));
    title.push(Span::styled(hint, theme::dim()));
    Line::from(title)
}

/// Clear a panel that holds `width` by `height` in the middle of `area`,
/// and return what it holds: a filled block, or one with a frame around it
/// where the terminal gives no fill.
fn panel(frame: &mut Frame, area: Rect, width: u16, height: u16, colours: theme::Palette) -> Rect {
    let height = (height + 2).min(area.height);
    let filled = Rect {
        x: area.x + (area.width.saturating_sub(width)) / 2,
        y: area.y + (area.height - height) / 3,
        width: width.min(area.width),
        height,
    };
    let (block, outer) = match colours.raised {
        Some(raised) => (Block::new().style(Style::new().bg(raised)), filled),
        None => (
            Block::bordered()
                .border_type(BorderType::Rounded)
                .border_style(theme::dim()),
            with_sides(filled, area),
        ),
    };
    frame.render_widget(Clear, outer);
    frame.render_widget(block, outer);
    Rect {
        y: filled.y + 1,
        height: filled.height.saturating_sub(2),
        ..filled
    }
}

/// `inner` with a column more on each side that `area` has, where a
/// frame's sides go without covering what `inner` holds.
fn with_sides(inner: Rect, area: Rect) -> Rect {
    let x = inner.x.saturating_sub(1).max(area.x);
    let right = (inner.right() + 1).min(area.right());
    Rect {
        x,
        width: right - x,
        ..inner
    }
}
