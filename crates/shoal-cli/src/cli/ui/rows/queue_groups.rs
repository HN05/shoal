use crate::client::output::queue::machine_hold_label;
use crate::model::{EntryWait, HoldCause, MachineEntry, QueueEntry, Queues};
use crate::state::QueueState;

/// What a queue entry is doing, which `shoal queue` groups its entries by,
/// in the order it lists the groups.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum QueueGroup {
    Starting,
    Next,
    Held,
    WaitsForUpdate,
    Blocked,
    Failed,
}

impl QueueGroup {
    pub fn of(entry: &QueueEntry) -> Self {
        match (entry.state, &entry.wait) {
            (QueueState::Starting, _) => Self::Starting,
            (QueueState::Failed, _) => Self::Failed,
            (QueueState::Queued, Some(EntryWait::Held { .. })) => Self::Held,
            (QueueState::Queued, Some(EntryWait::WaitsForUpdate)) => Self::WaitsForUpdate,
            (QueueState::Queued, Some(EntryWait::Blocked)) => Self::Blocked,
            (QueueState::Queued, Some(EntryWait::Next) | None) => Self::Next,
        }
    }

    fn heading(self) -> &'static str {
        match self {
            Self::Starting => "Starting",
            Self::Next => "Next",
            Self::Held => "Held",
            Self::WaitsForUpdate => "Waiting for an update",
            Self::Blocked => "Blocked",
            Self::Failed => "Failed",
        }
    }
}

/// Order `queues`' entries by their group, each group in rank order.
pub fn group_queue(queues: &mut Queues) {
    (queues.entries).sort_by_key(|listed| QueueGroup::of(&listed.entry));
}

/// The lines of `shoal queue` for the grouped `queues`, whose `rows` give
/// each entry's row and then each pooled start's: each machine's hold of
/// every heavy start once, then each group of entries under its heading,
/// then the pooled starts under theirs.
pub fn queue_lines(queues: &Queues, rows: Vec<String>) -> Vec<String> {
    let mut lines = machine_hold_lines(&queues.entries);
    if let Some(disk) = &queues.disk {
        lines.insert(0, disk.to_string());
    }
    let mut rows = rows.into_iter();
    let mut group = None;
    for listed in &queues.entries {
        let of = QueueGroup::of(&listed.entry);
        if group != Some(of) {
            lines.push(of.heading().to_owned());
            group = Some(of);
        }
        lines.extend(rows.next());
    }
    if !queues.pooled.is_empty() {
        lines.push("In the hub's pool".to_owned());
        lines.extend(rows);
    }
    lines
}

/// A line for each machine whose hold of every heavy start holds any of
/// `entries`, naming the machine where another one's entries are listed.
fn machine_hold_lines(entries: &[MachineEntry]) -> Vec<String> {
    let named = entries.iter().any(|listed| listed.elsewhere().is_some());
    let mut holds: Vec<(Option<&str>, &HoldCause, usize)> = Vec::new();
    for listed in entries {
        let Some(cause) = machine_hold(&listed.entry) else {
            continue;
        };
        let machine = listed.machine.as_ref().map(|machine| machine.name.as_str());
        match holds.iter_mut().find(|(held, ..)| *held == machine) {
            Some((_, _, count)) => *count += 1,
            None => holds.push((machine, cause, 1)),
        }
    }
    (holds.into_iter())
        .map(|(machine, cause, count)| {
            let line = machine_hold_label(cause, count);
            match machine.filter(|_| named) {
                Some(machine) => format!("{machine}: {line}"),
                None => line,
            }
        })
        .collect()
}

fn machine_hold(entry: &QueueEntry) -> Option<&HoldCause> {
    match &entry.wait {
        Some(EntryWait::Held { machine, .. }) if entry.state == QueueState::Queued => {
            machine.as_ref()
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests;
