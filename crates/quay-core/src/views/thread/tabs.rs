//! The threads of a space, which a client shows apart from its agent's
//! session.
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::item_numbers::ItemNumber;

use super::{requests::shown_number, timeline::involves};
use crate::{Model, views::status::asks_user};

/// A thread of a space, as a client lists it beside the agent's session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadTab {
    pub thread: ItemNumber,
    /// Its number as Shoal shows it, such as `3.1`.
    pub number: String,
    pub title: String,
    /// Whether it waits for the user's turn.
    pub waits: bool,
    pub resolved: bool,
}

/// The threads `space` opened, holds or numbers, oldest first.
pub(crate) fn tabs(model: &Model, space: &SpaceId) -> Vec<ThreadTab> {
    let mut threads: Vec<_> = (model.replica.threads())
        .filter(|thread| involves(thread, space))
        .collect();
    threads.sort_by_key(|thread| (thread.created_at, thread.id));
    (threads.into_iter())
        .map(|thread| ThreadTab {
            thread: thread.number,
            number: shown_number(thread.number),
            title: thread.name.clone(),
            waits: asks_user(thread, space),
            resolved: thread.resolution.is_some(),
        })
        .collect()
}

#[cfg(test)]
mod tests;
