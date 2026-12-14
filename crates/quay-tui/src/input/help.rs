use crossterm::event::{KeyCode, KeyEvent};

use super::scroll;
use crate::shell::HelpState;

/// The shortcuts after `key`: scrolled, or closed by any key that
/// scrolls nothing.
pub fn key(mut shown: HelpState, key: KeyEvent) -> Option<HelpState> {
    let pending_g = std::mem::take(&mut shown.pending_g);
    match key.code {
        KeyCode::Char('g') if pending_g => shown.scroll = 0,
        KeyCode::Char('g') => shown.pending_g = true,
        _ => shown.scroll = scroll::key(shown.scroll, key)?,
    }
    Some(shown)
}

pub fn wheel(shown: &mut HelpState, up: bool) {
    shown.scroll = scroll::wheel(shown.scroll, up);
}
