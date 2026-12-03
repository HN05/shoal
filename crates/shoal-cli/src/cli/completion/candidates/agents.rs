//! What runs for a space's agents and work: queue entries, checkpoints,
//! triggers and running demos.
use std::collections::HashMap;

use anyhow::Result;
use clap_complete::engine::CompletionCandidate;

use crate::{
    client::connection::CommandPaths,
    model::{Checkpoint, QueueEntry},
    state::QueueKind,
};
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_protocol::demos::Running;
use shoal_protocol::protocol::ItemContext;
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::triggers::TriggerStatus;

/// This machine's queue entries.
pub(super) async fn queue_entries(paths: &CommandPaths) -> Result<Vec<CompletionCandidate>> {
    let entries = crate::client::queue::entries(paths).await?;
    let spaces = crate::client::spaces::list(paths).await?;
    let numbers = (spaces.iter()).map(|space| (space.id.clone(), space.number));
    Ok(queue_entry_candidates(&entries, &numbers.collect()))
}

/// Each entry by the number of the space whose agent it starts, among
/// `numbers`, as the queue's listing names it, else by its own ID, with
/// its name and state.
pub(in crate::cli::completion) fn queue_entry_candidates(
    entries: &[QueueEntry],
    numbers: &HashMap<SpaceId, SpaceNumber>,
) -> Vec<CompletionCandidate> {
    (entries.iter())
        .map(|entry| {
            let agent = matches!(entry.kind, QueueKind::Launch | QueueKind::Restore);
            let number = (entry.space()).and_then(|space| numbers.get(space));
            let value = match (agent, number) {
                (true, Some(number)) => number.to_string(),
                _ => entry.id.to_string(),
            };
            let help = format!("{} ({})", entry.name, entry.state);
            CompletionCandidate::new(value).help(Some(help.into()))
        })
        .collect()
}

/// The checkpoints of `workspace`.
pub(super) async fn checkpoints(
    paths: &CommandPaths,
    workspace: &SpaceSelector,
) -> Result<Vec<CompletionCandidate>> {
    let checkpoints = crate::client::recovery::checkpoints(paths, workspace).await?;
    Ok(checkpoint_candidates(&checkpoints.unwrap_or_default()))
}

/// Each checkpoint by its number, described by its name, else why it was
/// taken.
pub(in crate::cli::completion) fn checkpoint_candidates(
    checkpoints: &[Checkpoint],
) -> Vec<CompletionCandidate> {
    (checkpoints.iter())
        .map(|checkpoint| {
            let help = match &checkpoint.name {
                Some(name) => name.clone(),
                None => checkpoint.cause.to_string(),
            };
            CompletionCandidate::new(checkpoint.number.to_string()).help(Some(help.into()))
        })
        .collect()
}

/// The triggers of `workspace`'s repository and of the global config, or
/// the global config's alone without a workspace.
pub(super) async fn triggers(
    paths: &CommandPaths,
    workspace: Option<SpaceSelector>,
) -> Result<Vec<CompletionCandidate>> {
    let context = workspace.map(ItemContext::space);
    let triggers = crate::client::triggers::list(paths, context).await?;
    Ok(trigger_candidates(&triggers))
}

/// Each trigger by its name, described by its source and whether it is
/// paused.
pub(in crate::cli::completion) fn trigger_candidates(
    triggers: &[TriggerStatus],
) -> Vec<CompletionCandidate> {
    (triggers.iter())
        .map(|trigger| {
            let state = match trigger.paused {
                true => "paused",
                false => "active",
            };
            let help = format!("{} ({state})", trigger.source);
            CompletionCandidate::new(trigger.name.clone()).help(Some(help.into()))
        })
        .collect()
}

/// The demos running in `workspace`.
pub(super) async fn running_demos(
    paths: &CommandPaths,
    workspace: SpaceSelector,
) -> Result<Vec<CompletionCandidate>> {
    let demos = crate::client::demos::running(paths, Some(workspace)).await?;
    Ok(demo_candidates(&demos))
}

/// Each running demo by its name, described by its kind.
pub(in crate::cli::completion) fn demo_candidates(demos: &[Running]) -> Vec<CompletionCandidate> {
    (demos.iter())
        .map(|demo| {
            let help = demo.kind.to_string();
            CompletionCandidate::new(demo.launch.name.clone()).help(Some(help.into()))
        })
        .collect()
}
