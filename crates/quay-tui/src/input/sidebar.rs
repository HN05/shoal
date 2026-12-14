use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use quay_core::{
    Msg,
    views::{
        Screen,
        sidebar::{Project, Sidebar},
    },
};

use super::{Outcome, shows_main, typing};
use crate::{
    shell::{Focus, Shell},
    ui::sidebar::{Row, rows},
};

pub fn key(shell: &mut Shell, screen: &Screen, key: KeyEvent) -> Outcome {
    if shell.sidebar.filtering {
        return filter_key(shell, &screen.sidebar, key);
    }
    let rows = rows(&screen.sidebar);
    let last = rows.len().saturating_sub(1);
    let cursor = shell.sidebar.cursor.min(last);
    let pending_g = std::mem::take(&mut shell.sidebar.pending_g);
    match key.code {
        KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => Outcome::Quit,
        KeyCode::Char('q') => Outcome::Quit,
        KeyCode::Up | KeyCode::Char('k') => {
            shell.sidebar.cursor = cursor.saturating_sub(1);
            Outcome::none()
        }
        KeyCode::Down | KeyCode::Char('j') => {
            shell.sidebar.cursor = (cursor + 1).min(last);
            Outcome::none()
        }
        KeyCode::Char('g') if pending_g => {
            shell.sidebar.cursor = 0;
            Outcome::none()
        }
        KeyCode::Char('g') => {
            shell.sidebar.pending_g = true;
            Outcome::none()
        }
        KeyCode::Char('G') => {
            shell.sidebar.cursor = last;
            Outcome::none()
        }
        KeyCode::Enter | KeyCode::Right | KeyCode::Char('l') => open(shell, rows.get(cursor)),
        KeyCode::Char(':') => Outcome::one(Msg::OpenPalette),
        KeyCode::Char('n') => draft_thread(shell, project_of(&rows, cursor)),
        KeyCode::Char('o') => show_items(shell, project_of(&rows, cursor)),
        KeyCode::Char('D') => remove(rows.get(cursor)),
        KeyCode::Char('/') => {
            shell.sidebar.filtering = true;
            Outcome::none()
        }
        KeyCode::Char('?') => {
            shell.show_help();
            Outcome::none()
        }
        KeyCode::Tab | KeyCode::Esc if shows_main(screen) => {
            shell.focus = Focus::Thread;
            Outcome::none()
        }
        _ => Outcome::none(),
    }
}

/// Open the thread of `row`, or fold or unfold its project.
fn open(shell: &mut Shell, row: Option<&Row<'_>>) -> Outcome {
    match row {
        Some(Row::Project(project)) => Outcome::one(project.toggle.msg.clone()),
        Some(Row::Thread(thread)) => match &thread.open {
            Some(open) => {
                shell.focus = Focus::Thread;
                Outcome::one(open.msg.clone())
            }
            None => Outcome::none(),
        },
        None => Outcome::none(),
    }
}

/// Ask to remove the thread of `row`, where it has one to remove.
fn remove(row: Option<&Row<'_>>) -> Outcome {
    match row {
        Some(Row::Thread(thread)) => match &thread.remove {
            Some(remove) => Outcome::one(remove.msg.clone()),
            None => Outcome::none(),
        },
        _ => Outcome::none(),
    }
}

/// Draft a new thread in `project`, where it takes one, and type into
/// the draft.
fn draft_thread(shell: &mut Shell, project: Option<&Project>) -> Outcome {
    let Some(new_thread) = project.and_then(|project| project.new_thread.as_ref()) else {
        return Outcome::none();
    };
    shell.focus = Focus::Thread;
    Outcome::one(new_thread.msg.clone())
}

/// Show the open issues and PRs of `project` in the main view, where it
/// has a forge to list them from.
fn show_items(shell: &mut Shell, project: Option<&Project>) -> Outcome {
    let Some(items) = project.and_then(|project| project.items.as_ref()) else {
        return Outcome::none();
    };
    shell.focus = Focus::Thread;
    Outcome::one(items.msg.clone())
}

/// The project the row `cursor` is, or lists its thread under.
fn project_of<'a>(rows: &[Row<'a>], cursor: usize) -> Option<&'a Project> {
    rows.get(..=cursor)?.iter().rev().find_map(|row| match row {
        Row::Project(project) => Some(*project),
        Row::Thread(_) => None,
    })
}

/// Add the pasted `text` to the filter while the user types it.
pub fn paste(shell: &mut Shell, sidebar: &Sidebar, text: &str) -> Outcome {
    if !shell.sidebar.filtering {
        return Outcome::none();
    }
    shell.sidebar.cursor = 0;
    let filter = format!("{}{}", sidebar.filter, typing::in_one_line(text));
    Outcome::one(Msg::FilterSidebar(filter))
}

/// Edit the filter: enter keeps it, and escape drops it.
fn filter_key(shell: &mut Shell, sidebar: &Sidebar, key: KeyEvent) -> Outcome {
    let filter = match key.code {
        KeyCode::Enter => {
            shell.sidebar.filtering = false;
            return Outcome::none();
        }
        KeyCode::Esc => {
            shell.sidebar.filtering = false;
            String::new()
        }
        KeyCode::Backspace => {
            let mut filter = sidebar.filter.clone();
            filter.pop();
            filter
        }
        KeyCode::Char(character) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
            format!("{}{character}", sidebar.filter)
        }
        _ => return Outcome::none(),
    };
    shell.sidebar.cursor = 0;
    Outcome::one(Msg::FilterSidebar(filter))
}
