//! Items are queued in the transaction that changed their blockers, so a crash
//! before the forge edit leaves no section behind. An item a change queues
//! again while it is written stays for the next write.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_store::{Key, State, Write};

shoal_store::stored_record! {
    pub(crate) QueuedKind(Queued) kind blocker_section_items {
        fn key(queued: &Queued) -> Key {
            Key::new(queued.item.as_str())
        }
    }
    schema = crate::SCHEMA;
    writer = QueuedWriter;
    samples = tests::queued();
}

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct Queued {
    item: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pending: bool,
}

pub fn queue<'a>(db: &Write<'_>, items: impl IntoIterator<Item = &'a String>) {
    for item in items {
        let (item, pending) = (item.clone(), true);
        db.put(&QueuedWriter::new(), Queued { item, pending });
    }
}

pub(crate) fn all(state: &State) -> Vec<String> {
    state
        .all::<QueuedKind>()
        .map(|queued| queued.item.clone())
        .collect()
}

pub(super) fn start(db: &Write<'_>, item: &str) {
    if db.state().get::<QueuedKind>(&Key::new(item)).is_some() {
        let (item, pending) = (item.to_owned(), false);
        db.put(&QueuedWriter::new(), Queued { item, pending });
    }
}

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
