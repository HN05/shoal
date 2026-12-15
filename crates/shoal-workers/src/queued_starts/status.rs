//! Reporting a launch that admission returned to the queue.
use crate::{
    client::{connection::CommandPaths, queue},
    model::QueueEntry,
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
    Some(queued_launch_refusal(paths, queued).await)
}

pub(crate) fn requeued_launch(entry: &QueueEntry, entries: &[QueueEntry]) -> bool {
    entry.kind == QueueKind::Launch
        && entry.space().is_some()
        && entries.iter().any(|queued| {
            queued.id != entry.id
                && queued.kind == QueueKind::Launch
                && queued.state == QueueState::Queued
                && queued.space() == entry.space()
        })
}

pub(crate) async fn queued_launch_refusal(
    paths: &CommandPaths,
    entry: &QueueEntry,
) -> anyhow::Error {
    let disk = queue::on_machine(paths, shoal_protocol::hub::Location::Here)
        .await
        .ok()
        .and_then(|queue| queue.disk);
    match disk {
        Some(disk) => anyhow::anyhow!(
            "{} did not start: disk protection blocks this launch. The agent remains queued. {}. Run `shoal status` on {} outside a space to see the current disk problem",
            entry.name,
            disk.summary(),
            disk.machine
        ),
        None => anyhow::anyhow!(
            "{} did not start; the agent remains queued. Run `shoal queue` on the launch machine to see what holds it",
            entry.name
        ),
    }
}

#[cfg(test)]
mod tests;
