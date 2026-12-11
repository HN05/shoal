use quay_core::{
    Msg,
    views::panel::{Content, Loadable},
};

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
