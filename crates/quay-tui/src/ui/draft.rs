use quay_core::views::thread::DraftView;
use ratatui::{
    Frame,
    layout::{Position, Rect},
    text::{Line, Span},
    widgets::Paragraph,
};

use super::{
    field::{FieldView, field},
    text, theme,
};
use crate::shell::{DraftField, ThreadState};

/// The rows of a draft beside its task: its title, the branch, the hints
/// and the gaps between them.
const ROWS_BESIDE_TASK: u16 = 8;
const HINTS: &str = "enter start · tab switch field · ctrl+j newline · esc threads";

/// A draft as it shows: its lines, and where the cursor is among them
/// while the user types.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Drafted {
    lines: Vec<Line<'static>>,
    cursor: Option<(usize, usize)>,
}

/// Draw the draft of a new thread: the branch its worktree starts on and
/// the task its agent gets.
pub fn draw(frame: &mut Frame, area: Rect, view: &DraftView, state: &ThreadState) {
    let task_rows = area.height.saturating_sub(ROWS_BESIDE_TASK) as usize;
    let drafted = drafted(view, state, area.width as usize, task_rows);
    // An area too short for the draft cuts its last rows off.
    if let Some((row, column)) = drafted.cursor
        && row < area.height as usize
    {
        frame.set_cursor_position(Position::new(area.x + column as u16, area.y + row as u16));
    }
    frame.render_widget(Paragraph::new(drafted.lines), area);
}

/// The draft `view` at `columns`, its task in at most `task_rows` lines.
fn drafted(view: &DraftView, state: &ThreadState, columns: usize, task_rows: usize) -> Drafted {
    // A draft that starts takes no more typing.
    let typed = (!view.starting).then_some(state.draft_field);
    let none = "none: start it without a worktree";
    let branch = labelled("Branch  ", &view.branch, none, columns, 1);
    let task = &view.composer;
    let task = labelled(
        "Task    ",
        &task.text,
        &task.placeholder,
        columns,
        task_rows,
    );
    let branch = branch(typed == Some(DraftField::Branch), state.cursor);
    let task = task(typed == Some(DraftField::Task), state.cursor);
    let title = format!("New thread in {}", view.project);
    let title = Line::styled(text::truncate(&title, columns), theme::bold());
    let above_task = 2 + branch.lines.len();
    let cursor = typed.map(|field| match field {
        DraftField::Branch => (2 + branch.cursor.0, branch.cursor.1),
        DraftField::Task => (above_task + task.cursor.0, task.cursor.1),
    });
    let hints = view.composer.hint.clone().unwrap_or(HINTS.to_owned());
    let mut lines = vec![title, Line::default()];
    lines.extend(branch.lines);
    lines.extend(task.lines);
    lines.extend([Line::default(), Line::styled(hints, theme::dim())]);
    Drafted { lines, cursor }
}

/// A field of `text` after `label`, to draw by whether the user types
/// into it and where their cursor is.
fn labelled<'a>(
    label: &'static str,
    text: &'a str,
    placeholder: &'a str,
    columns: usize,
    rows: usize,
) -> impl Fn(bool, usize) -> FieldView + 'a {
    move |typed, cursor| {
        let (style, cursor) = match typed {
            true => (theme::accent().patch(theme::bold()), cursor),
            false => (theme::dim(), usize::MAX),
        };
        let label = Span::styled(label, style);
        field(text, cursor, placeholder, &label, columns, rows)
    }
}

#[cfg(test)]
mod tests;
