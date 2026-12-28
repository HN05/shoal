use std::sync::{Mutex, MutexGuard, PoisonError};

use shoal_ids::space_ids::SpaceId;

/// The spaces something of this daemon run does work on, each marked once per
/// work.
#[derive(Default)]
pub struct SpaceMarks(Mutex<Vec<SpaceId>>);

impl SpaceMarks {
    pub(crate) fn mark(&self, id: &SpaceId) -> SpaceMark<'_> {
        self.marked().push(id.clone());
        SpaceMark(self, id.clone())
    }

    pub fn contains(&self, id: &SpaceId) -> bool {
        self.marked().contains(id)
    }

    fn marked(&self) -> MutexGuard<'_, Vec<SpaceId>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[must_use = "the space is marked until this drops"]
pub(crate) struct SpaceMark<'a>(&'a SpaceMarks, SpaceId);

impl Drop for SpaceMark<'_> {
    fn drop(&mut self) {
        let mut marked = self.0.marked();
        if let Some(own) = marked.iter().position(|id| *id == self.1) {
            marked.swap_remove(own);
        }
    }
}

#[cfg(test)]
mod tests;
