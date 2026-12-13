use crossterm::event::{KeyCode, KeyEvent};
use quay_core::views::{Action, Screen};

use super::Outcome;
use crate::shell::{Focus, Shell};

/// What `key` does while the alerts of `screen` lie over the view: it
/// moves among them, marks the one the cursor is on or all of them read,
/// or shows the space of the one the cursor is on.
pub fn key(shell: &mut Shell, screen: &Screen, key: KeyEvent) -> Outcome {
    let last = screen.alerts.len().saturating_sub(1);
    let cursor = shell.alerts.cursor.min(last);
    let on_cursor = screen.alerts.get(cursor);
    match key.code {
        KeyCode::Char('j') | KeyCode::Down => shell.alerts.cursor = (cursor + 1).min(last),
        KeyCode::Char('k') | KeyCode::Up => shell.alerts.cursor = cursor.saturating_sub(1),
        KeyCode::Char('x') => return done(on_cursor.map(|alert| &alert.read)),
        KeyCode::Char('X') => return done(screen.read_alerts.as_ref()),
        KeyCode::Enter | KeyCode::Char('l') => {
            let Some(open) = on_cursor.and_then(|alert| alert.open.as_ref()) else {
                return Outcome::none();
            };
            shell.alerts.open = false;
            shell.focus = Focus::Thread;
            return done(Some(open));
        }
        KeyCode::Esc | KeyCode::Char('q') => shell.alerts.open = false,
        _ => {}
    }
    Outcome::none()
}

fn done(action: Option<&Action>) -> Outcome {
    Outcome::Send(
        action
            .map(|action| action.msg.clone())
            .into_iter()
            .collect(),
    )
}
