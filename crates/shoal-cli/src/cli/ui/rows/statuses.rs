use super::{Cell, status_cell, waiting_reasons};
use crate::cli::list_status::{self, ListStatus};
use crate::model::{QueueEntry, RunningBuild, Space};

#[derive(Default)]
pub struct Statuses {
    pub queued: Vec<QueueEntry>,
    /// The commands, seed builds and CI jobs this machine runs.
    pub running: Vec<RunningBuild>,
    /// The number of each space, the hidden ones a waiting CI job or seed
    /// build waits in among them, which a queued task's row leads with.
    pub numbers: super::SpaceNumbers,
}

impl Statuses {
    pub fn of(&self, space: &Space) -> ListStatus {
        ListStatus::of_queued_or_running(space, &self.queued, &self.running)
    }

    pub fn shown(&self, space: &Space) -> Vec<ListStatus> {
        let mut shown = vec![self.of(space)];
        for status in self.entries(space).into_iter().map(ListStatus::of_entry) {
            if !shown.contains(&status) {
                shown.push(status);
            }
        }
        shown
    }

    pub(super) fn entries(&self, space: &Space) -> Vec<&QueueEntry> {
        list_status::queued_in(space, &self.queued)
    }

    /// Sort `spaces` as lists show them: by status, then number.
    pub fn sort(&self, spaces: &mut [Space]) {
        spaces.sort_by_key(|space| (self.of(space), space.number));
    }
}

/// The cell of `status`, naming the queued agents `entries` with their
/// places in the queue: `queued (2)`, or after a status that wins over the
/// first, such as `process running, queued (2)`.
pub(super) fn place_cell(status: ListStatus, entries: &[&QueueEntry]) -> Cell {
    let (label, style) = status_cell(status);
    let places = (entries.iter().map(|entry| place_label(entry)))
        .collect::<Vec<_>>()
        .join("; ");
    match entries.first() {
        Some(first) if ListStatus::of_entry(first) == status => (places, style),
        Some(_) => (format!("{label}, {places}"), style),
        None => (label, style),
    }
}

fn place_label(entry: &QueueEntry) -> String {
    let label = ListStatus::of_entry(entry).label();
    let place = match entry.position {
        Some(position) => format!("{label} ({position})"),
        None => label.to_owned(),
    };
    place + &waiting_reasons(entry, false)
}
