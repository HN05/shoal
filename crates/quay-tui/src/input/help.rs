use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::{HALF_PAGE_LINES, WHEEL_LINES};
use crate::shell::HelpState;

/// The shortcuts after `key`: scrolled, or closed by any key that
/// scrolls nothing.
pub fn key(mut shown: HelpState, key: KeyEvent) -> Option<HelpState> {
    let control = key.modifiers.contains(KeyModifiers::CONTROL);
    let pending_g = std::mem::take(&mut shown.pending_g);
    match key.code {
        KeyCode::Char('d') if control => shown.scroll += HALF_PAGE_LINES,
        KeyCode::Char('u') if control => {
            shown.scroll = shown.scroll.saturating_sub(HALF_PAGE_LINES);
        }
        KeyCode::PageDown => shown.scroll += 2 * HALF_PAGE_LINES,
        KeyCode::PageUp => shown.scroll = shown.scroll.saturating_sub(2 * HALF_PAGE_LINES),
        KeyCode::Char('j') | KeyCode::Down => shown.scroll += 1,
        KeyCode::Char('k') | KeyCode::Up => shown.scroll = shown.scroll.saturating_sub(1),
        KeyCode::Char('g') if pending_g => shown.scroll = 0,
        KeyCode::Char('g') => shown.pending_g = true,
        KeyCode::Char('G') => shown.scroll = usize::MAX,
        _ => return None,
    }
    Some(shown)
}

pub fn wheel(shown: &mut HelpState, up: bool) {
    shown.scroll = match up {
        true => shown.scroll.saturating_sub(WHEEL_LINES),
        false => shown.scroll.saturating_add(WHEEL_LINES),
    };
}
