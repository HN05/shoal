use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::{HALF_PAGE_LINES, WHEEL_LINES};

/// Where `key` moves a list that shows from line `scroll`, if it scrolls
/// one. The frame keeps the line within the list.
pub fn key(scroll: usize, key: KeyEvent) -> Option<usize> {
    let control = key.modifiers.contains(KeyModifiers::CONTROL);
    Some(match key.code {
        KeyCode::Char('d') if control => scroll.saturating_add(HALF_PAGE_LINES),
        KeyCode::Char('u') if control => scroll.saturating_sub(HALF_PAGE_LINES),
        KeyCode::PageDown => scroll.saturating_add(2 * HALF_PAGE_LINES),
        KeyCode::PageUp => scroll.saturating_sub(2 * HALF_PAGE_LINES),
        KeyCode::Char('j') | KeyCode::Down => scroll.saturating_add(1),
        KeyCode::Char('k') | KeyCode::Up => scroll.saturating_sub(1),
        KeyCode::Char('G') => usize::MAX,
        _ => return None,
    })
}

pub fn wheel(scroll: usize, up: bool) -> usize {
    match up {
        true => scroll.saturating_sub(WHEEL_LINES),
        false => scroll.saturating_add(WHEEL_LINES),
    }
}
