use quay_core::views::thread::{Chooser, DraftView};
use ratatui::{
    Frame,
    layout::{Position, Rect},
    text::{Line, Span},
    widgets::Paragraph,
};

use super::{
    Palette,
    field::{FieldView, field},
    footer, text, theme,
};
use crate::{
    draft,
    shell::{DraftField, ThreadState},
};

/// The rows of a draft beside what it starts with: its title and the gap
/// under it, the block's edges and the keys.
const ROWS_AROUND_BLOCK: usize = 5;
const BRANCH_LABEL: &str = "branch ";
const NO_BRANCH: &str = "empty starts without a worktree";
const TYPING_KEYS: &[(&str, &str)] = &[
    ("enter", "start"),
    ("tab", "switch field"),
    ("ctrl+j", "newline"),
    ("esc", "threads"),
];
const ITEM_KEYS: &[(&str, &str)] = &[
    ("x", "start without it"),
    ("enter", "start"),
    ("tab", "switch field"),
    ("esc", "threads"),
];
const CHOOSING_KEYS: &[(&str, &str)] = &[
    ("h l", "choose"),
    ("enter", "start"),
    ("tab", "switch field"),
    ("esc", "threads"),
];

/// The pane a draft is written in: its lines, and where the cursor is
/// among them while the user types.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Pane {
    lines: Vec<Line<'static>>,
    cursor: Option<(usize, usize)>,
}

/// Draw the draft of a new thread: its title, and at the bottom, where a
/// thread is written to, the task its agent gets over the branch its
/// worktree starts on.
pub fn draw(
    frame: &mut Frame,
    area: Rect,
    view: &DraftView,
    state: &ThreadState,
    palette: Palette,
) {
    let columns = area.width as usize;
    let title = format!("New thread in {}", view.project);
    let title = Line::styled(text::truncate(&title, columns), theme::bold());
    frame.render_widget(
        title,
        Rect {
            height: 1.min(area.height),
            ..area
        },
    );
    let below_task = below_task(view, None, usize::MAX, columns).lines.len();
    let task_rows = (area.height as usize).saturating_sub(ROWS_AROUND_BLOCK + below_task);
    let pane = pane(view, state, palette, columns, task_rows);
    // The pane's last lines hold the field and its keys, so they stay when
    // it does not fit.
    let rows = pane.lines.len().min(area.height.saturating_sub(1) as usize);
    let hidden = pane.lines.len() - rows;
    let bottom = Rect {
        y: area.bottom() - rows as u16,
        height: rows as u16,
        ..area
    };
    if let Some((row, column)) = pane.cursor
        && row >= hidden
    {
        let row = bottom.y + (row - hidden) as u16;
        frame.set_cursor_position(Position::new(bottom.x + column as u16, row));
    }
    frame.render_widget(Paragraph::new(pane.lines[hidden..].to_vec()), bottom);
}

fn pane(
    view: &DraftView,
    state: &ThreadState,
    palette: Palette,
    columns: usize,
    task_rows: usize,
) -> Pane {
    // A draft that starts takes no more keys.
    let on = (!view.starting).then(|| draft::shown(view, state.draft_field));
    let room = columns.saturating_sub(theme::BLOCK_INDENT);
    let task_cursor = match on == Some(DraftField::Task) {
        true => state.cursor,
        false => usize::MAX,
    };
    let task = field(
        &view.composer.text,
        task_cursor,
        &view.composer.placeholder,
        &Span::raw(""),
        room,
        task_rows,
    );
    let below = below_task(view, on, state.cursor, room);
    let cursor = on.and_then(|field| {
        let (row, column) = match field {
            DraftField::Task => task.cursor,
            DraftField::Branch => {
                let (row, column) = below.cursor?;
                (task.lines.len() + row, column)
            }
            DraftField::Item | DraftField::Mode | DraftField::Agent => return None,
        };
        Some((theme::BLOCK_EDGE + row, theme::BLOCK_INDENT + column))
    });
    let mut written = task.lines;
    written.extend(below.lines);
    let mut lines = palette.block(written, columns);
    lines.push(keys(view, on, palette, columns));
    Pane { lines, cursor }
}

/// What a draft starts with, as it shows under the task.
struct BelowTask {
    lines: Vec<Line<'static>>,
    /// Where the cursor is among them while the user types the branch.
    cursor: Option<(usize, usize)>,
}

/// What a draft starts with under its task, after a gap: the item it
/// starts on, or the branch where its start names one, then the mode and
/// the agent once the daemon offers them. The field the keys are `on`
/// stands out.
fn below_task(
    view: &DraftView,
    on: Option<DraftField>,
    cursor: usize,
    columns: usize,
) -> BelowTask {
    let mut lines = vec![Line::default()];
    lines.extend(item(view, on == Some(DraftField::Item), columns));
    let mut typing = None;
    if view.takes_branch {
        let typed = on == Some(DraftField::Branch);
        let cursor = match typed {
            true => cursor,
            false => usize::MAX,
        };
        let branch = branch(view, typed, cursor, columns);
        typing = typed.then_some((lines.len() + branch.cursor.0, branch.cursor.1));
        lines.extend(branch.lines);
    }
    lines.extend(choosers(view, on));
    if lines.len() == 1 {
        lines.clear();
    }
    BelowTask {
        lines,
        cursor: typing,
    }
}

/// The item the thread starts on, after how it is named, which stands out
/// while the keys take it off the draft.
fn item(view: &DraftView, on: bool, columns: usize) -> Option<Line<'static>> {
    let item = view.item.as_ref()?;
    let label = format!("{} ", item.label);
    let room = columns.saturating_sub(text::width(&[Span::raw(label.clone())]));
    let title = text::truncate(&item.title, room);
    let title = match on {
        true => Span::styled(title, theme::bold()),
        false => Span::raw(title),
    };
    Some(Line::from(vec![
        Span::styled(label, label_style(on)),
        title,
    ]))
}

/// The branch the thread's worktree starts on, after its label, which
/// stands out while the user types into it.
fn branch(view: &DraftView, typed: bool, cursor: usize, columns: usize) -> FieldView {
    let label = Span::styled(BRANCH_LABEL, label_style(typed));
    field(&view.branch, cursor, NO_BRANCH, &label, columns, 1)
}

fn choosers(view: &DraftView, on: Option<DraftField>) -> Option<Line<'static>> {
    let spans: Vec<_> = [("mode ", DraftField::Mode), ("agent ", DraftField::Agent)]
        .into_iter()
        .filter_map(|(label, field)| Some((label, field, draft::chooser(view, field)?)))
        .flat_map(|(label, field, chooser)| chosen(label, chooser, on == Some(field)))
        .collect();
    (!spans.is_empty()).then(|| Line::from(spans))
}

fn chosen(label: &'static str, chooser: &Chooser, choosing: bool) -> [Span<'static>; 3] {
    let value = match choosing {
        true => Span::styled(format!("‹ {} ›", chooser.chosen), theme::bold()),
        false => Span::raw(chooser.chosen.clone()),
    };
    [
        Span::styled(label, label_style(choosing)),
        value,
        Span::raw("   "),
    ]
}

fn label_style(on: bool) -> ratatui::style::Style {
    match on {
        true => theme::accent(),
        false => theme::dim(),
    }
}

fn keys(
    view: &DraftView,
    on: Option<DraftField>,
    palette: Palette,
    columns: usize,
) -> Line<'static> {
    let choosing = on.is_some_and(|field| draft::chooser(view, field).is_some());
    let keys = match (on, choosing) {
        (Some(DraftField::Item), _) => (footer::normal(palette), ITEM_KEYS),
        (_, true) => (footer::normal(palette), CHOOSING_KEYS),
        (_, false) => (footer::insert(), TYPING_KEYS),
    };
    match &view.composer.hint {
        Some(hint) => Line::styled(format!("  {hint}"), theme::dim()),
        None => footer::line(keys.0, keys.1, "", columns),
    }
}

#[cfg(test)]
mod tests;
