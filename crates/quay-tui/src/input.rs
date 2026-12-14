mod alerts;
mod draft;
pub mod editing;
mod help;
mod items;
mod panel;
mod removal;
mod scroll;
mod settings;
mod sidebar;
mod thread;
mod typing;

use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseEvent, MouseEventKind,
};
use quay_core::{
    Msg,
    views::{
        Main, Screen, palette::Palette, panel::Panel, removal::RemovalView, settings::SettingsView,
        thread::ApprovalCard,
    },
};

use crate::shell::{AlertsState, Focus, RequestsState, Shell};

/// How many lines half a page scrolls.
const HALF_PAGE_LINES: usize = 10;

/// How many lines a turn of the mouse wheel scrolls.
const WHEEL_LINES: usize = 3;

/// What the client does about an event.
#[derive(Debug)]
pub enum Outcome {
    /// Go on, after sending the core these messages.
    Send(Vec<Msg>),
    /// Go on, after copying this text to the user's clipboard.
    Copy(String),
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
        Event::Paste(text) => handle_paste(shell, screen, &text),
        Event::Mouse(mouse) => handle_wheel(shell, screen, mouse),
        _ => Outcome::none(),
    }
}

/// What takes the keys and what the user pastes: what lies over the view,
/// or else the pane that has the focus.
enum Takes<'a> {
    Palette(&'a Palette),
    Removal(&'a RemovalView),
    Settings(&'a SettingsView),
    /// A request no thread shows.
    Request(&'a ApprovalCard),
    Alerts,
    Help,
    Sidebar,
    /// The right panel, which shows in the main view's place.
    Panel(&'a Panel),
    Main,
}

impl<'a> Takes<'a> {
    fn of(shell: &mut Shell, screen: &'a Screen) -> Self {
        if let Some(palette) = &screen.palette {
            return Self::Palette(palette);
        }
        if let Some(removal) = &screen.removal {
            return Self::Removal(removal);
        }
        if let Some(settings) = &screen.settings {
            return Self::Settings(settings);
        }
        if let Some(request) = request_over_view(shell, screen) {
            return Self::Request(request);
        }
        if alerts_over_view(shell, screen) {
            return Self::Alerts;
        }
        match (shell.help, shell.focus, crate::panel::shown(screen)) {
            (Some(_), ..) => Self::Help,
            (None, Focus::Sidebar, _) => Self::Sidebar,
            (None, Focus::Thread, Some((_, panel))) => Self::Panel(panel),
            (None, Focus::Thread, None) => Self::Main,
        }
    }

    /// Whether it is a pane of the view, which the keys that work
    /// anywhere reach.
    fn is_pane(&self) -> bool {
        matches!(self, Self::Sidebar | Self::Panel(_) | Self::Main)
    }
}

fn handle_key(shell: &mut Shell, screen: &Screen, key: KeyEvent) -> Outcome {
    shell.failure = None;
    shell.copied = false;
    let takes = Takes::of(shell, screen);
    if takes.is_pane()
        && let Some(outcome) = anywhere(shell, screen, key)
    {
        return outcome;
    }
    match takes {
        Takes::Palette(palette) => palette_key(shell, palette, key),
        Takes::Removal(asked) => removal::key(&mut shell.removal, asked, key),
        Takes::Settings(settings) => settings::key(shell, settings, key),
        Takes::Request(request) => request_key(shell, request, key),
        Takes::Alerts => alerts::key(shell, screen, key),
        Takes::Help => {
            shell.help = shell.help.and_then(|shown| help::key(shown, key));
            Outcome::none()
        }
        Takes::Sidebar => sidebar::key(shell, screen, key),
        Takes::Panel(panel) => panel::key(shell, panel, key),
        Takes::Main => main_key(shell, screen, key),
    }
}

/// Insert the pasted `text` into the field that takes the keys, if one
/// does.
fn handle_paste(shell: &mut Shell, screen: &Screen, text: &str) -> Outcome {
    match Takes::of(shell, screen) {
        Takes::Palette(palette) => {
            let query = format!("{}{}", palette.query, typing::in_one_line(text));
            Outcome::one(Msg::FilterPalette(query))
        }
        Takes::Sidebar => sidebar::paste(shell, &screen.sidebar, text),
        Takes::Main => typing::paste(shell, screen, text),
        Takes::Removal(_)
        | Takes::Settings(_)
        | Takes::Request(_)
        | Takes::Alerts
        | Takes::Help
        | Takes::Panel(_) => Outcome::none(),
    }
}

/// What `key` does in the main view. A view with nothing in it leaves
/// the keys to the sidebar.
fn main_key(shell: &mut Shell, screen: &Screen, key: KeyEvent) -> Outcome {
    match &screen.main {
        Main::Items(view) => items::key(shell, view, key),
        Main::Thread(view) => thread::key(shell, view, key),
        Main::Draft(view) => draft::key(shell, view, key),
        Main::Empty => {
            shell.enter_sidebar();
            sidebar::key(shell, screen, key)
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
        KeyCode::Char('n') => {
            shell.alerts = AlertsState {
                open: !screen.alerts.is_empty(),
                cursor: 0,
            };
            Some(Outcome::none())
        }
        KeyCode::Char('y') => {
            let kept = screen.notices.first()?.kept.as_ref()?;
            shell.copied = true;
            Some(Outcome::Copy(kept.text().to_owned()))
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

/// Whether the user's unread alerts lie over the view. They no longer do
/// once none is unread.
fn alerts_over_view(shell: &mut Shell, screen: &Screen) -> bool {
    shell.alerts.open &= !screen.alerts.is_empty();
    shell.alerts.open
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

/// What `key` does in the palette. What an item runs shows in the main
/// view, so running one gives that view the keys.
fn palette_key(shell: &mut Shell, palette: &Palette, key: KeyEvent) -> Outcome {
    let control = key.modifiers.contains(KeyModifiers::CONTROL);
    let msg = match key.code {
        KeyCode::Esc => Msg::ClosePalette,
        KeyCode::Enter => {
            if selects(palette) {
                shell.focus = Focus::Thread;
            }
            Msg::RunPalette
        }
        KeyCode::Up => Msg::MovePalette(-1),
        KeyCode::Down => Msg::MovePalette(1),
        KeyCode::Char('p' | 'k') if control => Msg::MovePalette(-1),
        KeyCode::Char('n' | 'j') if control => Msg::MovePalette(1),
        KeyCode::Backspace => {
            let mut query = palette.query.clone();
            query.pop();
            Msg::FilterPalette(query)
        }
        KeyCode::Char(character) if !control => {
            Msg::FilterPalette(format!("{}{character}", palette.query))
        }
        _ => return Outcome::none(),
    };
    Outcome::one(msg)
}

/// Whether `palette` has an item to run.
fn selects(palette: &Palette) -> bool {
    let mut items = palette.groups.iter().flat_map(|group| &group.items);
    items.any(|item| item.selected)
}

/// Turn the wheel over the shortcuts or a removal's losses while they
/// show, else over what
/// shows beside the sidebar: the right panel while it is open, else the
/// thread. What else lies over the view takes no wheel.
fn handle_wheel(shell: &mut Shell, screen: &Screen, mouse: MouseEvent) -> Outcome {
    let up = match mouse.kind {
        MouseEventKind::ScrollUp => true,
        MouseEventKind::ScrollDown => false,
        _ => return Outcome::none(),
    };
    let takes = Takes::of(shell, screen);
    if let (Takes::Help, Some(shown)) = (&takes, &mut shell.help) {
        help::wheel(shown, up);
    }
    if let Takes::Removal(_) = takes {
        removal::wheel(&mut shell.removal, up);
    }
    if !takes.is_pane() {
        return Outcome::none();
    }
    match (crate::panel::shown(screen), &screen.main) {
        (Some((_, panel)), _) => {
            panel::wheel(&mut shell.panel, panel, up);
            Outcome::none()
        }
        (None, Main::Thread(view)) => thread::wheel(shell, view, up),
        (None, Main::Draft(_) | Main::Items(_) | Main::Empty) => Outcome::none(),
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
