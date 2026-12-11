mod draft;
pub mod editing;
mod items;
mod panel;
mod settings;
mod sidebar;
mod thread;
mod typing;

use quay_core::{
    Msg,
    views::{Main, Screen},
};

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

/// Whether `screen` shows something the keys can go to beside the sidebar.
fn shows_main(screen: &Screen) -> bool {
    matches!(
        screen.main,
        Main::Thread(_) | Main::Draft(_) | Main::Items(_)
    )
}
