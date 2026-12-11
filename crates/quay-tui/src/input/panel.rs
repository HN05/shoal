use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use quay_core::{Msg, views::panel::Panel};

use super::{HALF_PAGE_LINES, Outcome, WHEEL_LINES};
use crate::{
    panel::{open, rows},
    shell::{PanelState, Shell},
};

/// What `key` does while `panel` shows in the thread's place: it moves
/// among rows that open, and else scrolls.
pub fn key(shell: &mut Shell, panel: &Panel, key: KeyEvent) -> Outcome {
    let pending_g = std::mem::take(&mut shell.panel.pending_g);
    let control = key.modifiers.contains(KeyModifiers::CONTROL);
    let rows = rows(&panel.content);
    let state = &mut shell.panel;
    match key.code {
        KeyCode::Char('d') if control => state.scroll += HALF_PAGE_LINES,
        KeyCode::Char('u') if control => {
            state.scroll = state.scroll.saturating_sub(HALF_PAGE_LINES);
        }
        KeyCode::Char('c') if control => return Outcome::Quit,
        KeyCode::Char(_) if control => {}
        KeyCode::Char('j') | KeyCode::Down if rows > 0 => state.cursor += 1,
        KeyCode::Char('k') | KeyCode::Up if rows > 0 => {
            state.cursor = state.cursor.saturating_sub(1)
        }
        KeyCode::Char('j') | KeyCode::Down => state.scroll += 1,
        KeyCode::Char('k') | KeyCode::Up => state.scroll = state.scroll.saturating_sub(1),
        KeyCode::Char('g') if pending_g => (state.scroll, state.cursor) = (0, 0),
        KeyCode::Char('t') if pending_g => return tab_after(panel, 1),
        KeyCode::Char('T') if pending_g => return tab_after(panel, -1),
        KeyCode::Char('g') => state.pending_g = true,
        KeyCode::Char('G') => (state.scroll, state.cursor) = (usize::MAX, usize::MAX),
        KeyCode::BackTab => return tab_after(panel, 1),
        KeyCode::Enter => {
            return Outcome::Send(open(&panel.content, state.cursor).into_iter().collect());
        }
        KeyCode::Char('r') => {
            let reload = panel.reload.as_ref().map(|reload| reload.msg.clone());
            return Outcome::Send(reload.into_iter().collect());
        }
        KeyCode::Esc => return Outcome::one(panel.close.msg.clone()),
        KeyCode::Char('h') | KeyCode::Left | KeyCode::Tab => shell.enter_sidebar(),
        KeyCode::Char('?') => shell.help = true,
        KeyCode::Char(':') => return Outcome::one(Msg::OpenPalette),
        KeyCode::Char('q') => return Outcome::Quit,
        _ => {}
    }
    Outcome::none()
}

/// Turn the wheel over `panel`, `up` or down: it moves among rows that
/// open, and else scrolls.
pub fn wheel(state: &mut PanelState, panel: &Panel, up: bool) {
    match (rows(&panel.content) > 0, up) {
        (true, true) => state.cursor = state.cursor.saturating_sub(1),
        (true, false) => state.cursor += 1,
        (false, true) => state.scroll = state.scroll.saturating_sub(WHEEL_LINES),
        (false, false) => state.scroll = state.scroll.saturating_add(WHEEL_LINES),
    }
}

/// Open the tab `by` after the open one, around the ends.
fn tab_after(panel: &Panel, by: isize) -> Outcome {
    let count = panel.tabs.len() as isize;
    let Some(open) = panel.tabs.iter().position(|tab| tab.selected) else {
        return Outcome::none();
    };
    let next = (open as isize + by).rem_euclid(count) as usize;
    Outcome::one(panel.tabs[next].open.msg.clone())
}
