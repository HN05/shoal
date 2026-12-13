use quay_core::{
    Msg,
    views::{
        Action,
        thread::{ApprovalCard, Composer, QuestionCard, Request, ThreadTab, ThreadView},
    },
};

use crate::shell::{Mode, Tab, ThreadState};

/// The tab of `view` that shows: the one the user chose while the space
/// has its thread, or else the agent's session.
pub fn shown_tab(view: &ThreadView, state: &ThreadState) -> Tab {
    match state.tab {
        Tab::Thread(number) if thread_of(view, number).is_some() => state.tab,
        _ => Tab::Session,
    }
}

/// The tabs of `view` in the order they show.
pub fn tabs(view: &ThreadView) -> Vec<Tab> {
    let threads = view.threads.iter().map(|tab| Tab::Thread(tab.thread));
    std::iter::once(Tab::Session).chain(threads).collect()
}

/// The tab `steps` after the one that shows, around the ends.
pub fn tab_after(view: &ThreadView, state: &ThreadState, steps: isize) -> Tab {
    let tabs = tabs(view);
    let shown = shown_tab(view, state);
    let index = tabs.iter().position(|tab| *tab == shown).unwrap_or(0) as isize;
    tabs[(index + steps).rem_euclid(tabs.len() as isize) as usize]
}

fn thread_of(
    view: &ThreadView,
    number: shoal_protocol::item_numbers::ItemNumber,
) -> Option<&ThreadTab> {
    view.threads.iter().find(|tab| tab.thread == number)
}

/// What a key does to a thread's agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentControl {
    Interrupt,
    Resume,
}

impl AgentControl {
    /// The key that does it, and what a footer calls it.
    pub const fn hint(self) -> (&'static str, &'static str) {
        match self {
            Self::Interrupt => ("s", "interrupt"),
            Self::Resume => ("r", "resume"),
        }
    }

    /// The control `view` offers now, with what does it.
    pub fn of(view: &ThreadView) -> Option<(Self, &Action)> {
        (view.header.actions.iter()).find_map(|action| match action.msg {
            Msg::Interrupt(_) => Some((Self::Interrupt, action)),
            Msg::Resume(_) => Some((Self::Resume, action)),
            _ => None,
        })
    }
}

/// What the bottom of a thread shows and the keys go to.
#[derive(Debug, Clone, Copy)]
pub enum BottomPane<'a> {
    Composer(&'a Composer),
    Approval(&'a ApprovalCard),
    /// What a question offers to pick, until the user writes an answer
    /// instead.
    Picks(&'a QuestionCard),
    Question(&'a QuestionCard),
    /// A thread that does not wait for the user.
    Quiet(&'a ThreadTab),
}

impl<'a> BottomPane<'a> {
    /// With the agent's session, the oldest approval that waits, unless
    /// the user writes a message instead, or else the composer. With a
    /// thread, its question while it waits for the user: the picks it
    /// offers, unless the user writes an answer instead.
    pub fn of(view: &'a ThreadView, state: &ThreadState) -> Self {
        match shown_tab(view, state) {
            Tab::Session => match approval(view) {
                Some(card) if !state.composing => Self::Approval(card),
                _ => Self::Composer(&view.composer),
            },
            Tab::Thread(number) => {
                let question = view.requests.iter().find_map(|request| match request {
                    Request::Question(card) if card.thread == number => Some(card),
                    _ => None,
                });
                match (question, thread_of(view, number)) {
                    (Some(card), _) if !card.offered.is_empty() && !state.composing => {
                        Self::Picks(card)
                    }
                    (Some(card), _) => Self::Question(card),
                    (None, Some(tab)) => Self::Quiet(tab),
                    (None, None) => Self::Composer(&view.composer),
                }
            }
        }
    }
}

impl BottomPane<'_> {
    fn has_field(&self) -> bool {
        matches!(self, Self::Composer(_) | Self::Question(_))
    }
}

/// The mode the keys of the thread `view` are in: insert only while its
/// bottom has a field the user types in, so a thread whose question went
/// while the user answered it takes the keys of normal mode.
pub fn mode(view: &ThreadView, state: &ThreadState) -> Mode {
    match BottomPane::of(view, state).has_field() {
        true => state.mode,
        false => Mode::Normal,
    }
}

/// The oldest approval of `view` that waits for the user.
pub fn approval(view: &ThreadView) -> Option<&ApprovalCard> {
    view.requests.iter().find_map(|request| match request {
        Request::Approval(card) => Some(card),
        Request::Question(_) => None,
    })
}
