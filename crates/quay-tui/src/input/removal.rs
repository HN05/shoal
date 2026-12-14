use crossterm::event::{KeyCode, KeyEvent};
use quay_core::views::removal::RemovalView;

use super::Outcome;

/// Confirm the removal the user is asked about, or leave it. Only `y`
/// confirms, so a key meant for the view under it removes nothing.
pub fn key(removal: &RemovalView, key: KeyEvent) -> Outcome {
    match (key.code, &removal.confirm) {
        (KeyCode::Char('y'), Some(confirm)) => Outcome::one(confirm.msg.clone()),
        (KeyCode::Esc | KeyCode::Char('n' | 'q'), _) => Outcome::one(removal.cancel.msg.clone()),
        _ => Outcome::none(),
    }
}
