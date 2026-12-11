mod draft;
pub mod editing;
mod items;
mod panel;
mod settings;
mod sidebar;
mod thread;
mod typing;

use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseEvent, MouseEventKind,
};
use quay_core::{
    Msg,
    views::{Main, Screen, palette::Palette, thread::ApprovalCard},
};

use crate::shell::{Focus, RequestsState, Shell};

/// How many lines half a page scrolls.
const HALF_PAGE_LINES: usize = 10;

/// How many lines a turn of the mouse wheel scrolls the timeline.
const WHEEL_LINES: usize = 3;

/// What the client does about an event.
#[derive(Debug)]
pub enum Outcome {
    /// Go on, after sending the core these messages.
    Send(Vec<Msg>),
    Quit,
}

impl Outcome {
    fn none() -> Self {
        Self::Send(Vec::new())
    }

    fn one(msg: Msg) -> Self {
        Self::Send(vec![msg])
    }
}

/// Apply `event` to `shell`, given the `screen` it was made on.
pub fn handle(shell: &mut Shell, screen: &Screen, event: Event) -> Outcome {
    match event {
        Event::Key(key) if key.kind != KeyEventKind::Release => handle_key(shell, screen, key),
        Event::Paste(text) => typing::paste(shell, screen, &text),
        Event::Mouse(mouse) => {
            scroll_by_wheel(shell, mouse);
            Outcome::none()
        }
        _ => Outcome::none(),
    }
}

fn handle_key(shell: &mut Shell, screen: &Screen, key: KeyEvent) -> Outcome {
    shell.failure = None;
    if let Some(palette) = &screen.palette {
        return Outcome::Send(palette_key(palette, key));
    }
    if let Some(settings) = &screen.settings {
        return settings::key(shell, settings, key);
    }
    if let Some(request) = request_over_view(shell, screen) {
        return request_key(shell, request, key);
    }
    if shell.help {
        shell.help = false;
        return Outcome::none();
    }
    if let Some(outcome) = anywhere(shell, screen, key) {
        return outcome;
    }
    match (shell.focus, &screen.panel) {
        (Focus::Sidebar, _) => sidebar::key(shell, screen, key),
        (Focus::Thread, Some(panel)) => panel::key(shell, panel, key),
        (Focus::Thread, None) => main_key(shell, screen, key),
    }
}

/// What `key` does in the main view.
fn main_key(shell: &mut Shell, screen: &Screen, key: KeyEvent) -> Outcome {
    match &screen.main {
        Main::Items(view) => items::key(shell, view, key),
        Main::Thread(view) => thread::key(shell, view, key),
        Main::Draft(view) => draft::key(shell, view, key),
        Main::Empty => {
            shell.focus = Focus::Sidebar;
            Outcome::none()
        }
    }
}

/// What a key does wherever the keys go, if it is such a key.
fn anywhere(shell: &mut Shell, screen: &Screen, key: KeyEvent) -> Option<Outcome> {
    if !key.modifiers.contains(KeyModifiers::CONTROL) {
        return None;
    }
    match key.code {
        KeyCode::Char('p') => Some(Outcome::one(Msg::OpenPalette)),
        KeyCode::Char('b') => {
            shell.sidebar.shown = !shell.sidebar.shown;
            if !shell.sidebar.shown {
                shell.focus = Focus::Thread;
            }
            Some(Outcome::none())
        }
        KeyCode::Char('r') => {
            shell.requests = RequestsState {
                open: !screen.requests_without_space.is_empty(),
                choice: 0,
            };
            Some(Outcome::none())
        }
        KeyCode::Char('x') => {
            let dismiss = screen
                .notices
                .first()
                .map(|notice| notice.dismiss.msg.clone());
            Some(Outcome::Send(dismiss.into_iter().collect()))
        }
        _ => None,
    }
}

/// The request no thread shows that lies over the view. It no longer
/// does once none waits.
fn request_over_view<'a>(shell: &mut Shell, screen: &'a Screen) -> Option<&'a ApprovalCard> {
    let first = screen.requests_without_space.first();
    shell.requests.open &= first.is_some();
    first.filter(|_| shell.requests.open)
}

/// What `key` does while a request no thread shows lies over the view.
fn request_key(shell: &mut Shell, request: &ApprovalCard, key: KeyEvent) -> Outcome {
    match key.code {
        KeyCode::Esc | KeyCode::Char('q') => {
            shell.requests.open = false;
            Outcome::none()
        }
        _ => thread::decide(&mut shell.requests.choice, request, key),
    }
}

fn palette_key(palette: &Palette, key: KeyEvent) -> Vec<Msg> {
    let msg = match key.code {
        KeyCode::Esc => Msg::ClosePalette,
        KeyCode::Enter => Msg::RunPalette,
        KeyCode::Up => Msg::MovePalette(-1),
        KeyCode::Down => Msg::MovePalette(1),
        KeyCode::Char('p' | 'k') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            Msg::MovePalette(-1)
        }
        KeyCode::Char('n' | 'j') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            Msg::MovePalette(1)
        }
        KeyCode::Backspace => {
            let mut query = palette.query.clone();
            query.pop();
            Msg::FilterPalette(query)
        }
        KeyCode::Char(character) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
            Msg::FilterPalette(format!("{}{character}", palette.query))
        }
        _ => return Vec::new(),
    };
    vec![msg]
}

fn scroll_by_wheel(shell: &mut Shell, mouse: MouseEvent) {
    match mouse.kind {
        MouseEventKind::ScrollUp => shell.thread.scroll += WHEEL_LINES,
        MouseEventKind::ScrollDown => {
            shell.thread.scroll = shell.thread.scroll.saturating_sub(WHEEL_LINES);
        }
        _ => {}
    }
}

/// Whether `screen` shows something the keys can go to beside the sidebar.
fn shows_main(screen: &Screen) -> bool {
    matches!(
        screen.main,
        Main::Thread(_) | Main::Draft(_) | Main::Items(_)
    )
}

#[cfg(test)]
mod tests;
