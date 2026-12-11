mod draft;
mod field;
mod footer;
pub mod items;
mod markdown;
mod notices;
mod overlay;
mod panel;
pub mod sidebar;
mod text;
mod theme;
mod thread;

pub use theme::Palette;

use quay_core::views::{Main, Screen};
use ratatui::{Frame, layout::Rect, text::Line};

use crate::shell::{Focus, Shell};

/// The narrowest terminal that shows the sidebar beside the thread.
const WIDE: u16 = 90;

/// Which frame of an animation shows, counted in the client's ticks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Tick(pub u64);

impl Tick {
    const SPINNER: [&'static str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

    /// The mark of work under way.
    pub fn spinner(self) -> &'static str {
        Self::SPINNER[self.0 as usize % Self::SPINNER.len()]
    }
}

/// How a frame draws what it shows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Look {
    pub tick: Tick,
    pub palette: Palette,
    /// Whether the keys type into the field, which then shows the cursor.
    pub typing: bool,
}

/// What a frame could show, which the shell keeps its scrolls and cursors
/// within.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Drawn {
    /// How many lines of the timeline lie above the frame's when it shows
    /// the timeline's end.
    pub timeline_overflow: usize,
    pub sidebar_rows: usize,
    /// How many lines of the panel lie below the frame's when it shows the
    /// panel's start.
    pub panel_overflow: usize,
    /// How many rows of the panel open something.
    pub panel_rows: usize,
    /// How many open issues and PRs the frame lists.
    pub item_rows: usize,
    /// Whether the frame shows work under way, whose mark moves.
    pub animated: bool,
}

/// Draw `screen` as `shell` shows it.
pub fn draw(frame: &mut Frame, screen: &Screen, shell: &Shell) -> Drawn {
    let (sidebar_area, main_area) = columns(frame.area(), shell);
    let mut drawn = Drawn {
        sidebar_rows: sidebar::rows(&screen.sidebar).len(),
        ..Drawn::default()
    };
    if let Some(area) = sidebar_area {
        let cursor = (shell.focus == Focus::Sidebar).then_some(shell.sidebar.cursor);
        sidebar::draw(frame, area, &screen.sidebar, cursor, shell.palette);
    }
    if let Some(area) = main_area {
        let area = notices::below(frame, area, screen, shell.failure.as_deref());
        draw_view(frame, area, screen, shell, &mut drawn);
    }
    draw_overlay(frame, screen, shell);
    drawn
}

/// Draw what the keys go to beside the sidebar: the right panel while it
/// is open, else the main view. `drawn` takes what the frame could show.
fn draw_view(frame: &mut Frame, area: Rect, screen: &Screen, shell: &Shell, drawn: &mut Drawn) {
    if let Some(panel) = &screen.panel {
        drawn.panel_overflow = draw_panel(frame, area, screen, panel, shell);
        drawn.panel_rows = crate::panel::rows(&panel.content);
    } else {
        drawn.item_rows = item_rows(&screen.main);
        drawn.timeline_overflow = draw_main(frame, area, &screen.main, shell);
        drawn.animated = animated(&screen.main);
    }
}

/// Draw what lies over the view, if anything does.
fn draw_overlay(frame: &mut Frame, screen: &Screen, shell: &Shell) {
    let (area, colours) = (frame.area(), shell.palette);
    if let Some(palette) = &screen.palette {
        overlay::palette(frame, area, palette, colours);
    } else if let Some(settings) = &screen.settings {
        overlay::settings::draw(frame, area, settings, shell.settings_cursor, colours);
    } else if shell.requests.open {
        let (requests, choice) = (&screen.requests_without_space, shell.requests.choice);
        overlay::requests::draw(frame, area, requests, choice, colours);
    } else if shell.help {
        overlay::help(frame, area, colours);
    }
}

/// Draw `panel` in the thread's place, under the thread's title.
fn draw_panel(
    frame: &mut Frame,
    area: Rect,
    screen: &Screen,
    panel: &quay_core::views::panel::Panel,
    shell: &Shell,
) -> usize {
    let area = thread::padded(area);
    let title = match &screen.main {
        Main::Thread(view) => Some(thread::title(view, area.width as usize)),
        Main::Draft(_) | Main::Empty | Main::Items(_) => None,
    };
    panel::draw(frame, area, title, panel, &shell.panel, shell.palette)
}

/// Draw `main`, and return how many lines of a thread's timeline lie above
/// what shows at its end.
fn draw_main(frame: &mut Frame, area: Rect, main: &Main, shell: &Shell) -> usize {
    match main {
        Main::Thread(view) => thread::draw(frame, area, view, shell),
        Main::Draft(view) => {
            draft::draw(frame, thread::padded(area), view, &shell.thread);
            0
        }
        Main::Items(view) => {
            items::draw(
                frame,
                thread::padded(area),
                view,
                &shell.items,
                shell.palette,
            );
            0
        }
        Main::Empty => {
            empty(frame, area);
            0
        }
    }
}

fn item_rows(main: &Main) -> usize {
    match main {
        Main::Items(view) => items::rows(view).count(),
        Main::Thread(_) | Main::Draft(_) | Main::Empty => 0,
    }
}

fn animated(main: &Main) -> bool {
    matches!(main, Main::Thread(view) if thread::animated(view))
}

/// Where the sidebar and the main view go: side by side on a wide
/// terminal, and otherwise only the one that has the keys.
fn columns(area: Rect, shell: &Shell) -> (Option<Rect>, Option<Rect>) {
    if !shell.sidebar.shown {
        return (None, Some(area));
    }
    if area.width < WIDE {
        return match shell.focus {
            Focus::Sidebar => (Some(area), None),
            Focus::Thread => (None, Some(area)),
        };
    }
    let width = (area.width / 4).clamp(28, 40);
    let sidebar = Rect { width, ..area };
    let main = Rect {
        x: area.x + width + 1,
        width: area.width - width - 1,
        ..area
    };
    (Some(sidebar), Some(main))
}

fn empty(frame: &mut Frame, area: Rect) {
    let hint = Line::styled(
        " Open a thread, or press n on a project to start one.",
        theme::dim(),
    );
    frame.render_widget(hint, area);
}

#[cfg(test)]
mod tests;
