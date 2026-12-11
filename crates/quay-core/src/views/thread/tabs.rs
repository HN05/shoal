use shoal_ids::space_ids::SpaceId;
use shoal_protocol::item_numbers::ItemNumber;

use super::{requests::shown_number, timeline::involves};
use crate::{Model, views::status::asks_user};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadTab {
    pub thread: ItemNumber,
    pub number: String,
    pub title: String,
    pub waits: bool,
    pub resolved: bool,
}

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
