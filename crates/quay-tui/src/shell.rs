use shoal_protocol::item_numbers::ItemNumber;

use crate::ui::{Drawn, OverlayDrawn, Palette, Tick, ViewDrawn};

/// What the terminal client keeps that the core does not: where the keys
/// go, and which part of each view shows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Shell {
    pub focus: Focus,
    pub sidebar: SidebarState,
    pub thread: ThreadState,
    pub panel: PanelState,
    pub items: ItemsState,
    /// Which of the settings the cursor is on, while they show.
    pub settings_cursor: usize,
    pub requests: RequestsState,
    pub alerts: AlertsState,
    /// What tells the thread the main view shows apart from another.
    pub shown: Option<String>,
    /// The shortcuts, while they show.
    pub help: Option<HelpState>,
    pub removal: RemovalState,
    /// Why what the user last asked of the terminal or the desktop failed,
    /// until the next key.
    pub failure: Option<String>,
    /// Whether the user's last key copied what the first notice keeps.
    pub copied: bool,
    /// Which frame of its animations the next draw shows.
    pub tick: Tick,
    /// Whether the last frame showed work under way.
    pub animated: bool,
    pub palette: Palette,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Focus {
    #[default]
    Sidebar,
    Thread,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SidebarState {
    pub shown: bool,
    /// The row the cursor is on, among the rows the sidebar lists.
    pub cursor: usize,
    /// Whether the keys edit the filter.
    pub filtering: bool,
    /// Whether a `g` waits for the key that completes it.
    pub pending_g: bool,
}

impl Default for SidebarState {
    fn default() -> Self {
        Self {
            shown: true,
            cursor: 0,
            filtering: false,
            pending_g: false,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ThreadState {
    /// How many lines the timeline is scrolled up from its end.
    pub scroll: usize,
    /// Whether the last frame showed the timeline's first line.
    pub at_top: bool,
    /// Where the cursor is in the field the user types in.
    pub cursor: usize,
    /// The option the cursor is on in the request that waits.
    pub choice: usize,
    /// Whether the user writes a message while a request waits.
    pub composing: bool,
    /// Which of the thread's tabs shows.
    pub tab: Tab,
    /// Whether the keys move about the thread or type into it.
    pub mode: Mode,
    /// Whether a `g` waits for the key that completes it.
    pub pending_g: bool,
    /// Whether the plan shows every step.
    pub plan_open: bool,
    pub draft_field: DraftField,
}

/// What the keys do in a thread, as in vi.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Mode {
    /// The keys scroll, switch tabs and choose.
    #[default]
    Normal,
    /// The keys type into the field.
    Insert,
}

/// A part of a thread that shows on its own.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Tab {
    /// The agent's session, with the messages to the agent.
    #[default]
    Session,
    /// One of the space's threads.
    Thread(ItemNumber),
}

impl ThreadState {
    /// Show `tab` from its end, with the cursor at its field's end.
    pub fn show(&mut self, tab: Tab) {
        self.tab = tab;
        self.scroll = 0;
        self.cursor = usize::MAX;
        self.choice = 0;
    }
}

/// Whether the requests no thread shows lie over the view, and which
/// option of the first the cursor is on.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RequestsState {
    pub open: bool,
    pub choice: usize,
}

/// Whether the user's unread alerts lie over the view, and which of them
/// the cursor is on.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AlertsState {
    pub open: bool,
    pub cursor: usize,
}

/// Where the user is among a repository's open issues and PRs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ItemsState {
    pub cursor: usize,
    pub pending_g: bool,
}

/// Where the user is in the panel that shows in the thread's place.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PanelState {
    /// How many lines lie above what shows.
    pub scroll: usize,
    /// Which of the rows that open the cursor is on.
    pub cursor: usize,
    /// The tab the last frame showed, which the scroll and cursor are in.
    pub shown: Option<&'static str>,
    pub pending_g: bool,
}

/// The field of a new thread's draft the keys go to: one the user types
/// in, or one that chooses among what the daemon offers.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DraftField {
    #[default]
    Task,
    /// The item the thread starts on, which the keys take off the draft.
    Item,
    Branch,
    Mode,
    Agent,
}

/// Where the shortcuts are scrolled to.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HelpState {
    /// The line they show first.
    pub scroll: usize,
    pub pending_g: bool,
}

/// Where what a removal takes is scrolled to, while the user is asked to
/// confirm it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RemovalState {
    /// The line it shows first.
    pub scroll: usize,
    /// Whether a frame showed its last line. None before the first frame.
    pub end_shown: Option<bool>,
}

impl RemovalState {
    /// Whether no frame cut off what the removal takes, or one showed its
    /// end since.
    pub fn read(self) -> bool {
        self.end_shown != Some(false)
    }

    /// The state after a frame that left `hidden` lines below those it
    /// shows from the start.
    fn fitted(self, hidden: usize) -> Self {
        let scroll = self.scroll.min(hidden);
        Self {
            scroll,
            end_shown: Some(self.end_shown == Some(true) || scroll == hidden),
        }
    }
}

impl Shell {
    pub fn show_help(&mut self) {
        self.help = Some(HelpState::default());
    }

    /// Give the sidebar the keys, and show it where the user hid it.
    pub fn enter_sidebar(&mut self) {
        self.focus = Focus::Sidebar;
        self.sidebar.shown = true;
    }

    /// Keep what the last frame could not show within what it drew. What
    /// it did not draw keeps its place.
    pub fn fit(&mut self, drawn: Drawn) {
        match drawn.view {
            Some(ViewDrawn::Thread { overflow }) => {
                self.thread.at_top = self.thread.scroll >= overflow;
                self.thread.scroll = self.thread.scroll.min(overflow);
            }
            Some(ViewDrawn::Panel { first, rows }) => {
                self.panel.scroll = first;
                self.panel.cursor = self.panel.cursor.min(rows.saturating_sub(1));
            }
            Some(ViewDrawn::Items { rows }) => {
                self.items.cursor = self.items.cursor.min(rows.saturating_sub(1));
            }
            None => {}
        }
        if let (Some(help), Some(OverlayDrawn::Help { hidden })) = (&mut self.help, drawn.overlay) {
            help.scroll = help.scroll.min(hidden);
        }
        self.removal = match drawn.overlay {
            Some(OverlayDrawn::Removal { hidden }) => self.removal.fitted(hidden),
            _ => RemovalState::default(),
        };
        self.sidebar.cursor = (self.sidebar.cursor).min(drawn.sidebar_rows.saturating_sub(1));
        self.animated = drawn.animated;
    }

    /// Show the panel's `tab` from its start, when it is another than the
    /// last frame showed.
    pub fn follow_panel(&mut self, tab: Option<&'static str>) {
        if self.panel.shown != tab {
            self.panel = PanelState {
                shown: tab,
                ..PanelState::default()
            };
        }
    }

    /// Show `thread` from its end with the cursor at its field's end, when
    /// it is another thread than the last frame showed.
    pub fn follow(&mut self, thread: Option<String>) {
        if self.shown == thread {
            return;
        }
        self.thread = ThreadState {
            cursor: usize::MAX,
            ..ThreadState::default()
        };
        self.items = ItemsState::default();
        if thread.is_none() {
            self.enter_sidebar();
        }
        self.shown = thread;
    }
}

#[cfg(test)]
mod tests;
