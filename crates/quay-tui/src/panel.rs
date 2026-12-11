use quay_core::{
    Msg,
    views::{
        Main, Screen,
        panel::{Content, Loadable, Panel},
        thread::ThreadView,
    },
};

/// The right panel of `screen` with the thread whose place it shows in.
/// It shows in no other view's: a draft or a project's items show
/// without it, and it shows again with the next thread.
pub fn shown(screen: &Screen) -> Option<(&ThreadView, &Panel)> {
    match (&screen.main, &screen.panel) {
        (Main::Thread(view), Some(panel)) => Some((view, panel)),
        _ => None,
    }
}

/// How many rows of the panel's `content` open something.
pub fn rows(content: &Content) -> usize {
    match content {
        Content::Pr(cards) => cards.len(),
        Content::Preview(Loadable::Loaded(previews)) => previews.len(),
        _ => 0,
    }
}

/// What opens the row of the panel's `content` at `cursor`.
pub fn open(content: &Content, cursor: usize) -> Option<Msg> {
    match content {
        Content::Pr(cards) => cards.get(cursor).map(|card| card.open.msg.clone()),
        Content::Preview(Loadable::Loaded(previews)) => {
            let open = previews.get(cursor)?.open.as_ref()?;
            Some(open.msg.clone())
        }
        _ => None,
    }
}
