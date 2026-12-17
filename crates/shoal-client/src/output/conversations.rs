use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_protocol::threads::Thread;

use crate::forge::items::item::Item;

/// The conversation a conversation verb changed: a Shoal thread, or the
/// issue or PR whose post it changed.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Conversed {
    Thread(Box<Thread>),
    Item(Box<Item>),
}

impl From<Thread> for Conversed {
    fn from(thread: Thread) -> Self {
        Self::Thread(Box::new(thread))
    }
}

impl From<Item> for Conversed {
    fn from(item: Item) -> Self {
        Self::Item(Box::new(item))
    }
}
