use crossterm::event::{KeyCode, KeyEvent};
use quay_core::{
    Msg,
    views::settings::{Control, SettingsView},
};

use super::Outcome;
use crate::shell::Shell;

/// What `key` does while the settings show: it moves among them, and
/// changes the one the cursor is on.
pub fn key(shell: &mut Shell, view: &SettingsView, key: KeyEvent) -> Outcome {
    let last = view.rows.len().saturating_sub(1);
    let cursor = shell.settings_cursor.min(last);
    let control = view.rows.get(cursor).map(|row| &row.control);
    match key.code {
        KeyCode::Char('j') | KeyCode::Down => shell.settings_cursor = (cursor + 1).min(last),
        KeyCode::Char('k') | KeyCode::Up => shell.settings_cursor = cursor.saturating_sub(1),
        KeyCode::Enter | KeyCode::Char(' ' | 'l') | KeyCode::Right => {
            return Outcome::Send(
                control
                    .and_then(|control| changed(control, 1))
                    .into_iter()
                    .collect(),
            );
        }
        KeyCode::Char('h') | KeyCode::Left => {
            return Outcome::Send(
                control
                    .and_then(|control| changed(control, -1))
                    .into_iter()
                    .collect(),
            );
        }
        KeyCode::Esc | KeyCode::Char('q') => {
            shell.settings_cursor = 0;
            return Outcome::one(view.close.msg.clone());
        }
        _ => {}
    }
    Outcome::none()
}

/// What sets `control` to its value `by` after the one it has, around the
/// ends: a toggle has two.
fn changed(control: &Control, by: isize) -> Option<Msg> {
    match control {
        Control::Toggle { toggle, .. } => Some(toggle.msg.clone()),
        Control::Choice { options } => {
            let selected = options.iter().position(|option| option.selected)?;
            let next = (selected as isize + by).rem_euclid(options.len() as isize) as usize;
            Some(options[next].choose.msg.clone())
        }
    }
}
