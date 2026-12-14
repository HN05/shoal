use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use quay_core::{
    Msg,
    views::items::{ItemRow, ItemsView},
};

use super::Outcome;
use crate::{shell::Shell, ui::items::rows};

/// What `key` does on a repository's open issues and PRs.
pub fn key(shell: &mut Shell, view: &ItemsView, key: KeyEvent) -> Outcome {
    let pending_g = std::mem::take(&mut shell.items.pending_g);
    let last = rows(view).count().saturating_sub(1);
    let state = &mut shell.items;
    let on_cursor = rows(view).nth(state.cursor.min(last));
    match key.code {
        KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            return Outcome::Quit;
        }
        KeyCode::Char(_) if key.modifiers.contains(KeyModifiers::CONTROL) => {}
        KeyCode::Char('j') | KeyCode::Down => state.cursor = (state.cursor + 1).min(last),
        KeyCode::Char('k') | KeyCode::Up => state.cursor = state.cursor.saturating_sub(1),
        KeyCode::Char('g') if pending_g => state.cursor = 0,
        KeyCode::Char('g') => state.pending_g = true,
        KeyCode::Char('G') => state.cursor = last,
        KeyCode::Enter | KeyCode::Char('l') => return Outcome::Send(goes(on_cursor)),
        KeyCode::Char('o') => return Outcome::Send(opens(on_cursor)),
        KeyCode::Char('s') => return Outcome::Send(starts(on_cursor)),
        KeyCode::Char('n') => return Outcome::one(view.new_thread.msg.clone()),
        KeyCode::Char('h') | KeyCode::Left | KeyCode::Tab | KeyCode::Esc => {
            shell.enter_sidebar();
        }
        KeyCode::Char('?') => shell.show_help(),
        KeyCode::Char(':') => return Outcome::one(Msg::OpenPalette),
        KeyCode::Char('q') => return Outcome::Quit,
        _ => {}
    }
    Outcome::none()
}

/// What opens `row` on its forge.
fn opens(row: Option<&ItemRow>) -> Vec<Msg> {
    let open = row.and_then(|row| row.actions.first());
    open.map(|open| open.msg.clone()).into_iter().collect()
}

/// What drafts a thread that starts on `row`, where no thread works it.
fn starts(row: Option<&ItemRow>) -> Vec<Msg> {
    let start = row.and_then(|row| row.start.as_ref());
    start.map(|start| start.msg.clone()).into_iter().collect()
}

/// What goes to the first space that links `row`, or else opens it on its
/// forge, where no space does.
fn goes(row: Option<&ItemRow>) -> Vec<Msg> {
    let go = row.and_then(|row| row.actions.get(1).or(row.actions.first()));
    go.map(|go| go.msg.clone()).into_iter().collect()
}
