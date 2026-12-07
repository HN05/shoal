//! The items whose sections Shoal is yet to write, queued in the
//! transaction that changed their blockers, so a crash before the forge
//! edit leaves no section behind. An item a change queues again while it
//! is written stays for the next write.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_store::{Key, State, Write};

shoal_store::stored_record! {
    /// An item whose section waits to be written.
    pub(crate) QueuedKind(Queued) kind blocker_section_items {
        fn key(queued: &Queued) -> Key {
            Key::new(queued.item.as_str())
        }
    }
    schema = crate::SCHEMA;
    writer = QueuedWriter;
    samples = tests::queued();
}

/// A queued item, by its URL.
#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct Queued {
    item: String,
    /// Whether a change queued it since its write started.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pending: bool,
}

pub fn queue<'a>(db: &Write<'_>, items: impl IntoIterator<Item = &'a String>) {
    for item in items {
        let (item, pending) = (item.clone(), true);
        db.put(&QueuedWriter::new(), Queued { item, pending });
    }
}

/// Every queued item.
pub(super) fn all(state: &State) -> Vec<String> {
    state
        .all::<QueuedKind>()
        .map(|queued| queued.item.clone())
        .collect()
}

/// Record that the write of `item` that starts now covers every change
/// queued so far.
pub(super) fn start(db: &Write<'_>, item: &str) {
    if db.state().get::<QueuedKind>(&Key::new(item)).is_some() {
        let (item, pending) = (item.to_owned(), false);
        db.put(&QueuedWriter::new(), Queued { item, pending });
    }
}

/// Forget `item` unless a change queued it again since its write started.
pub(super) fn written(db: &Write<'_>, item: &str) {
    let key = Key::new(item);
    if db
        .state()
        .get::<QueuedKind>(&key)
        .is_some_and(|queued| !queued.pending)
    {
        db.remove(&QueuedWriter::new(), &key);
    }
}

#[cfg(test)]
mod tests;
