pub mod approval;
mod bottom;
mod header;
mod picks;
pub mod status;
mod tabs;
mod timeline;

use std::ops::Range;

use quay_core::views::{
    status::{Status, Tone},
    thread::{Content, EarlierSession, ThreadView, TimelineItem, WorkState},
};
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Position, Rect},
    text::Line,
    widgets::Paragraph,
};

use super::{Look, text, theme};
use crate::{
    pane::shown_tab,
    shell::{Focus, Mode, Shell, Tab, ThreadState},
};

/// The fewest lines of the timeline the bottom pane leaves.
const TIMELINE_ROWS: u16 = 3;

/// Draw the thread `view`: its title, its tabs, the timeline of the tab
/// that shows from where `state` scrolled it, and its bottom pane. Returns how many lines of the timeline
/// lie above what shows.
pub fn draw(frame: &mut Frame, area: Rect, view: &ThreadView, shell: &Shell) -> usize {
    let area = padded(area);
    let columns = area.width as usize;
    let state = &shell.thread;
    let look = Look {
        tick: shell.tick,
        palette: shell.palette,
        typing: shell.focus == Focus::Thread && state.mode == Mode::Insert,
    };
    let bar = tabs::bar(view, shown_tab(view, state), look.palette, columns);
    // The tabs stand a line below the title, where there are any.
    let bar_rows = 2 * u16::from(bar.is_some());
    let above = 2 + bar_rows + TIMELINE_ROWS;
    let room = area.height.saturating_sub(above);
    let pane = bottom::pane(view, state, look, columns, room as usize);
    let pane_rows = (pane.lines.len() as u16).min(room);
    let [title, tabs, _, timeline, _, bottom] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(bar_rows),
        Constraint::Length(1),
        Constraint::Fill(1),
        Constraint::Length(1),
        Constraint::Length(pane_rows),
    ])
    .areas(area);
    frame.render_widget(header::title(&view.header, columns), title);
    if let Some(bar) = bar {
        frame.render_widget(Paragraph::new(vec![Line::default(), bar]), tabs);
    }
    let overflow = draw_timeline(frame, timeline, view, state, look);
    let shown = shown_of(&pane, pane_rows as usize);
    if let Some((row, column)) = pane.cursor
        && shown.contains(&row)
    {
        let row = bottom.y + (row - shown.start) as u16;
        frame.set_cursor_position(Position::new(bottom.x + column as u16, row));
    }
    frame.render_widget(Paragraph::new(pane.lines[shown].to_vec()), bottom);
    overflow
}

/// The lines of `pane` that show in `rows`: its last ones, which hold the
/// field and its hints, unless the line it keeps lies before them.
fn shown_of(pane: &bottom::Pane, rows: usize) -> Range<usize> {
    let last = pane.lines.len() - rows;
    let first = pane.kept.map_or(last, |kept| kept.min(last));
    first..first + rows
}

/// Whether `view` shows work under way.
pub fn animated(view: &ThreadView) -> bool {
    let runs = |item: &TimelineItem| matches!(&item.content, Content::Work(work) if work.state == WorkState::Running);
    view.header.status == Status::Working || view.timeline.iter().any(runs)
}

/// Draw the timeline's lines that end `scroll` lines above its end, and
/// return how many lines lie above what the area can show at its end.
fn draw_timeline(
    frame: &mut Frame,
    area: Rect,
    view: &ThreadView,
    state: &ThreadState,
    look: Look,
) -> usize {
    let lines = timeline_lines(view, shown_tab(view, state), look, area.width as usize);
    let scroll = state.scroll;
    let height = area.height as usize;
    let overflow = lines.len().saturating_sub(height);
    let scroll = scroll.min(overflow);
    let end = lines.len() - scroll;
    let start = end.saturating_sub(height);
    // A short timeline sits at the bottom, beside the pane the user types in.
    let shown = Rect {
        y: area.y + (height - (end - start)) as u16,
        height: (end - start) as u16,
        ..area
    };
    frame.render_widget(Paragraph::new(lines[start..end].to_vec()), shown);
    if scroll > 0 {
        let more = Line::styled(format!(" ↓ {scroll} more "), theme::reversed());
        let width = (more.width() as u16).min(area.width);
        let corner = Rect {
            x: area.right() - width,
            y: area.bottom().saturating_sub(1),
            width,
            height: 1.min(area.height),
        };
        frame.render_widget(more, corner);
    }
    overflow
}

/// The lines at `columns` of the timeline's items that `tab` shows, a blank
/// line between them. The agent's session ends with why it does not show,
/// while it does not.
fn timeline_lines(view: &ThreadView, tab: Tab, look: Look, columns: usize) -> Vec<Line<'static>> {
    let earlier = view.earlier.as_ref().filter(|_| tab == Tab::Session);
    let mut lines: Vec<Line<'static>> = earlier
        .map(|earlier| earlier_line(earlier, columns))
        .into_iter()
        .collect();
    for item in view.timeline.iter().filter(|item| shows(tab, item)) {
        if !lines.is_empty() {
            lines.push(Line::default());
        }
        lines.extend(timeline::item_lines(item, tab, look, columns));
    }
    let lost = view.session_lost.as_ref().filter(|_| tab == Tab::Session);
    if let Some(reason) = lost {
        if !lines.is_empty() {
            lines.push(Line::default());
        }
        let note = format!("The agent's session does not show: {reason}");
        lines.push(Line::styled(text::truncate(&note, columns), theme::dim()));
    }
    lines
}

/// What tells that the agent's session starts before what the timeline
/// holds, and how the user reads more of it.
fn earlier_line(earlier: &EarlierSession, columns: usize) -> Line<'static> {
    let (note, style) = match (&earlier.failure, earlier.reading) {
        (_, true) => ("Reading earlier in the session…".to_owned(), theme::dim()),
        (Some(reason), false) => (
            format!("Earlier in the session does not show: {reason} · k reads again"),
            theme::tone(Tone::Attention),
        ),
        (None, false) => (
            "↑ The session starts earlier · k reads more".to_owned(),
            theme::dim(),
        ),
    };
    Line::styled(text::truncate(&note, columns), style)
}

/// Whether `item` belongs to `tab`: a thread's tab holds what was said in
/// it, and the session's everything else.
fn shows(tab: Tab, item: &TimelineItem) -> bool {
    let thread = match &item.content {
        Content::Said(said) => said.thread,
        _ => None,
    };
    match tab {
        Tab::Session => thread.is_none(),
        Tab::Thread(number) => thread == Some(number),
    }
}

/// The first line of `view`: what it is, by its title and number.
pub fn title(view: &ThreadView, columns: usize) -> Line<'static> {
    header::title(&view.header, columns)
}

/// The area inside a column of padding on each side.
pub fn padded(area: Rect) -> Rect {
    Rect {
        x: area.x + 1,
        y: area.y + 1,
        width: area.width.saturating_sub(2),
        height: area.height.saturating_sub(1),
    }
}
