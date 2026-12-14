mod draft;
mod field;
mod footer;
mod home;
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
use ratatui::{Frame, layout::Rect};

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

/// What a frame showed, which the shell keeps its scrolls and cursors
/// within.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Drawn {
    pub sidebar_rows: usize,
    /// What the frame drew beside the sidebar that scrolls or has rows.
    /// The shell keeps its place in what the frame did not draw.
    pub view: Option<ViewDrawn>,
    /// What the frame drew over the view that scrolls.
    pub overlay: Option<OverlayDrawn>,
    /// Whether the frame shows work under way, whose mark moves.
    pub animated: bool,
}

/// How many lines of an overlay lie below the frame's when it shows the
/// overlay's start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverlayDrawn {
    Help {
        hidden: usize,
    },
    /// What a removal the daemon checked takes.
    Removal {
        hidden: usize,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewDrawn {
    Thread {
        /// How many lines of the timeline lie above the frame's when it
        /// shows the timeline's end.
        overflow: usize,
    },
    Panel {
        /// The line of the panel the frame shows first.
        first: usize,
        /// How many rows of the panel open something.
        rows: usize,
    },
    Items {
        /// How many open issues and PRs the frame lists.
        rows: usize,
    },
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
        let area = notices::below(frame, area, screen, shell.failure.as_deref(), shell.copied);
        drawn.view = draw_view(frame, area, screen, shell);
        drawn.animated =
            matches!(drawn.view, Some(ViewDrawn::Thread { .. })) && animated(&screen.main);
    }
    drawn.overlay = draw_overlay(frame, screen, shell);
    drawn
}

/// Draw what the keys go to beside the sidebar: the right panel in the
/// place of the thread it is open on, else the main view.
fn draw_view(frame: &mut Frame, area: Rect, screen: &Screen, shell: &Shell) -> Option<ViewDrawn> {
    if let Some((view, panel)) = crate::panel::shown(screen) {
        let area = thread::padded(area);
        let title = thread::title(view, area.width as usize);
        let first = panel::draw(frame, area, title, panel, &shell.panel, shell.palette);
        let rows = crate::panel::rows(&panel.content);
        return Some(ViewDrawn::Panel { first, rows });
    }
    match &screen.main {
        Main::Thread(view) => {
            let overflow = thread::draw(frame, area, view, shell);
            Some(ViewDrawn::Thread { overflow })
        }
        Main::Draft(view) => {
            draft::draw(
                frame,
                thread::padded(area),
                view,
                &shell.thread,
                shell.palette,
            );
            None
        }
        Main::Items(view) => {
            let (area, state) = (thread::padded(area), &shell.items);
            items::draw(frame, area, view, state, shell.palette);
            let rows = items::rows(view).count();
            Some(ViewDrawn::Items { rows })
        }
        Main::Empty => {
            home::draw(frame, area);
            None
        }
    }
}

/// Draw what lies over the view, if anything does, and return what of it
/// scrolls.
fn draw_overlay(frame: &mut Frame, screen: &Screen, shell: &Shell) -> Option<OverlayDrawn> {
    let (area, colours) = (frame.area(), shell.palette);
    if let Some(palette) = &screen.palette {
        overlay::palette(frame, area, palette, colours);
    } else if let Some(removal) = &screen.removal {
        let hidden = overlay::removal::draw(frame, area, removal, shell.removal, colours)?;
        return Some(OverlayDrawn::Removal { hidden });
    } else if let Some(settings) = &screen.settings {
        overlay::settings::draw(frame, area, settings, shell.settings_cursor, colours);
    } else if shell.requests.open {
        let (requests, choice) = (&screen.requests_without_space, shell.requests.choice);
        overlay::requests::draw(frame, area, requests, choice, colours);
    } else if shell.alerts.open && !screen.alerts.is_empty() {
        overlay::alerts::draw(frame, area, &screen.alerts, shell.alerts.cursor, colours);
    } else if let Some(help) = shell.help {
        let hidden = overlay::help(frame, area, help.scroll, colours);
        return Some(OverlayDrawn::Help { hidden });
    }
    None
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

#[cfg(test)]
mod tests;
