use crate::{
    client::{
        connection::CommandPaths,
        output::queue::{blocked_by, wait_label},
        queue,
    },
    model::{DiskStatus, QueueEntry},
    state::{QueueKind, QueueState},
};
use anyhow::Error;
use shoal_ids::{queue_entry_ids::QueueEntryId, space_ids::SpaceId};

pub(crate) async fn launch_refusal(
    paths: &CommandPaths,
    id: &QueueEntryId,
    space: &SpaceId,
) -> Option<Error> {
    let entries = queue::entries(paths).await.ok()?;
    let queued = entries.iter().find(|entry| {
        entry.kind == QueueKind::Launch
            && entry.state == QueueState::Queued
            && entry.space() == Some(space)
    })?;
    if queue::started_workspace(paths, id.clone())
        .await
        .ok()?
        .is_some()
    {
        return None;
    }
    Some(queued_start_refusal(paths, queued).await)
}

/// The launch that waits in place of `entry`, which the daemon returned to the
/// queue under a new ID.
pub(crate) fn requeued_launch<'e>(
    entry: &QueueEntry,
    entries: &'e [QueueEntry],
) -> Option<&'e QueueEntry> {
    let space = entry.space().filter(|_| entry.kind == QueueKind::Launch)?;
    entries.iter().find(|queued| {
        queued.id != entry.id
            && queued.kind == QueueKind::Launch
            && queued.state == QueueState::Queued
            && queued.space() == Some(space)
    })
}

/// The daemon returned the start to the queue under its own ID.
pub(crate) fn returned_to_queue(started: &QueueEntry, current: &QueueEntry) -> bool {
    started.state == QueueState::Starting && current.state == QueueState::Queued
}

pub(crate) async fn queued_start_refusal(
    paths: &CommandPaths,
    entry: &QueueEntry,
) -> anyhow::Error {
    match disk_hold(paths).await {
        Some(disk) => held_by_disk(entry, &disk),
        None => {
            let space = match entry.space() {
                Some(id) => crate::client::spaces::shown(paths, id).await.to_string(),
                None => entry.id.to_string(),
            };
            still_queued(entry, &space)
        }
    }
}

/// `shoal queue start` takes a launch past everything but other work it
/// waits for and a setup that does not run.
fn still_queued(entry: &QueueEntry, space: &str) -> anyhow::Error {
    if let Some(hold) = &entry.setup_hold {
        return anyhow::anyhow!(
            "{} has not started yet; its agent remains queued{}: {hold}",
            entry.name,
            blocked_by(entry),
        );
    }
    let held = (entry.wait.as_ref())
        .and_then(|wait| wait_label(wait, false))
        .map_or_else(String::new, |label| format!(", {label}"));
    anyhow::anyhow!(
        "{} has not started yet; its agent remains queued{}{held}. Unless other work blocks it, `shoal queue start --attach {space}` starts it as soon as its setup is done",
        entry.name,
        blocked_by(entry),
    )
}

/// None while nothing does, as when a hold already cleared.
pub(crate) async fn disk_refusal(
    paths: &CommandPaths,
    entry: &QueueEntry,
) -> Option<anyhow::Error> {
    Some(held_by_disk(entry, &disk_hold(paths).await?))
}

async fn disk_hold(paths: &CommandPaths) -> Option<DiskStatus> {
    queue::on_machine(paths, shoal_protocol::hub::Location::Here)
        .await
        .ok()
        .and_then(|queue| queue.disk)
}

fn held_by_disk(entry: &QueueEntry, disk: &DiskStatus) -> anyhow::Error {
    anyhow::anyhow!(
        "{} did not start: disk protection on {} holds this {}. The agent remains queued. {}. Run `shoal status` on {} outside a space to see the current disk problem",
        entry.name,
        disk.machine,
        entry.kind,
        disk.summary(),
        disk.machine
    )
}

#[cfg(test)]
mod tests;
