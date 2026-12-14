use crossterm::event::{KeyCode, KeyEvent};
use quay_core::views::removal::RemovalView;

use super::{Outcome, scroll};
use crate::shell::RemovalState;

/// Confirm the removal the user is asked about, scroll what it takes, or
/// leave it. Only an unmodified `y` confirms, and only once the frame
/// showed the end of what the removal takes, so neither a key meant for
/// the view under it nor a warning the terminal cut off removes anything.
pub fn key(shown: &mut RemovalState, removal: &RemovalView, key: KeyEvent) -> Outcome {
    match (key.code, &removal.confirm) {
        (KeyCode::Char('y'), Some(confirm)) if key.modifiers.is_empty() && shown.read() => {
            Outcome::one(confirm.msg.clone())
        }
        (KeyCode::Esc | KeyCode::Char('n' | 'q'), _) => Outcome::one(removal.cancel.msg.clone()),
        _ => {
            shown.scroll = scroll::key(shown.scroll, key).unwrap_or(shown.scroll);
            Outcome::none()
        }
    }
}

pub fn wheel(shown: &mut RemovalState, up: bool) {
    shown.scroll = scroll::wheel(shown.scroll, up);
}
