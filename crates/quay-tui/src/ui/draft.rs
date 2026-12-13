use quay_core::views::thread::DraftView;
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
use crate::shell::{DraftField, ThreadState};

/// The rows of a draft beside its task: its title and the gap under it,
/// the block's edges, the gap above the branch, the branch and the keys.
const ROWS_BESIDE_TASK: usize = 7;
const BRANCH_LABEL: &str = "branch ";
const NO_BRANCH: &str = "empty starts a chat";
const KEYS: &[(&str, &str)] = &[
    ("enter", "start"),
    ("tab", "switch field"),
    ("ctrl+j", "newline"),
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
    let task_rows = (area.height as usize).saturating_sub(ROWS_BESIDE_TASK);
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
    // A draft that starts takes no more typing.
    let typed = (!view.starting).then_some(state.draft_field);
    let room = columns.saturating_sub(theme::BLOCK_INDENT);
    let cursor_in = |field: DraftField| match typed == Some(field) {
        true => state.cursor,
        false => usize::MAX,
    };
    let task = field(
        &view.composer.text,
        cursor_in(DraftField::Task),
        &view.composer.placeholder,
        &Span::raw(""),
        room,
        task_rows,
    );
    let branch = branch(
        view,
        typed == Some(DraftField::Branch),
        cursor_in(DraftField::Branch),
        room,
    );
    let cursor = typed.map(|field| {
        let (row, column) = match field {
            DraftField::Task => task.cursor,
            DraftField::Branch => (task.lines.len() + 1 + branch.cursor.0, branch.cursor.1),
        };
        (theme::BLOCK_EDGE + row, theme::BLOCK_INDENT + column)
    });
    let mut written = task.lines;
    written.push(Line::default());
    written.extend(branch.lines);
    let mut lines = palette.block(written, columns);
    lines.push(keys(view, columns));
    Pane { lines, cursor }
}

/// The branch the thread's worktree starts on, after its label, which
/// stands out while the user types into it.
fn branch(view: &DraftView, typed: bool, cursor: usize, columns: usize) -> FieldView {
    let style = match typed {
        true => theme::accent(),
        false => theme::dim(),
    };
    let label = Span::styled(BRANCH_LABEL, style);
    field(&view.branch, cursor, NO_BRANCH, &label, columns, 1)
}

/// The pane's last line: the keys of a draft, or that it starts.
fn keys(view: &DraftView, columns: usize) -> Line<'static> {
    match &view.composer.hint {
        Some(hint) => Line::styled(format!("  {hint}"), theme::dim()),
        None => footer::line(footer::insert(), KEYS, "", columns),
    }
}

#[cfg(test)]
mod tests;
