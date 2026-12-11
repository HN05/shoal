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
