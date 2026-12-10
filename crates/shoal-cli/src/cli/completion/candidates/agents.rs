use shoal_protocol::reach::Question;
use shoal_selectors::Selector;
use std::collections::HashMap;

use anyhow::Result;
use clap_complete::engine::CompletionCandidate;

use super::super::decorate::Target;
use crate::{
    client::connection::CommandPaths,
    model::{Checkpoint, QueueEntry},
    state::QueueKind,
    terminal::Session,
};
use shoal_ids::space_ids::{SpaceId, SpaceNumber};

use shoal_protocol::demos::{DemoUse, Running};
use shoal_protocol::saved::{Saved, SavedSession};
use shoal_protocol::space_names::SpaceSelector;

pub(super) async fn queue_entries(paths: &CommandPaths) -> Result<Vec<CompletionCandidate>> {
    let entries = crate::client::queue::entries(paths).await?;
    let spaces = crate::client::spaces::list(paths, Question::Control).await?;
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
                (true, Some(number)) => Selector::from(number).to_string(),
                _ => entry.id.to_string(),
            };
            let help = format!("{} ({})", entry.name, entry.state);
            CompletionCandidate::new(value).help(Some(help.into()))
        })
        .collect()
}

pub(super) async fn saved_executions(
    paths: &CommandPaths,
    space: &SpaceId,
    target: Target,
) -> Result<Vec<CompletionCandidate>> {
    let saved = crate::client::saved::read(paths, SpaceSelector::id(space)).await?;
    let offered = offered_executions(saved, target);
    Ok(saved_execution_candidates(&offered))
}

/// What `target` offers of `saved`: a discard leaves out an agent a
/// wrapper waits to restore, as the discard itself does.
pub(in crate::cli::completion) fn offered_executions(mut saved: Saved, target: Target) -> Saved {
    if target == Target::DiscardableExecutions {
        saved.retain_unattended();
    }
    saved
}

pub(in crate::cli::completion) fn saved_execution_candidates(
    saved: &Saved,
) -> Vec<CompletionCandidate> {
    let session = |session: &SavedSession, what: &str| {
        let agent = (session.agent.as_ref()).map_or_else(|| "agent".to_owned(), |a| a.to_string());
        let help = format!("{agent} ({what})");
        CompletionCandidate::new(session.id.to_string()).help(Some(help.into()))
    };
    let agents = (saved.agents.iter()).map(|agent| session(agent, "stopped"));
    let sessions = (saved.sessions.iter()).map(|last| session(last, "last session"));
    let commands = (saved.commands.iter()).map(|command| {
        let help = format!("{} (stopped command)", command.argv.join(" "));
        CompletionCandidate::new(command.id.to_string()).help(Some(help.into()))
    });
    agents.chain(sessions).chain(commands).collect()
}

pub(super) async fn sessions(
    paths: &CommandPaths,
    space: &SpaceId,
) -> Result<Vec<CompletionCandidate>> {
    let target = shoal_workers::attach::Target::by_id(paths, space.clone()).await?;
    Ok(session_candidates(&target.sessions(paths).await?))
}

pub(in crate::cli::completion) fn session_candidates(
    sessions: &[Session],
) -> Vec<CompletionCandidate> {
    (sessions.iter())
        .map(|session| {
            let agent = session.agent.as_ref().map(ToString::to_string);
            let stopped = session.stopped.is_some().then(|| "stopped".to_owned());
            let attached = (session.clients > 0).then(|| "attached".to_owned());
            let parts: Vec<_> = [agent, stopped, attached].into_iter().flatten().collect();
            let help = (!parts.is_empty()).then(|| parts.join(", ").into());
            CompletionCandidate::new(session.name.clone()).help(help)
        })
        .collect()
}

pub(super) async fn checkpoints(
    paths: &CommandPaths,
    workspace: &SpaceSelector,
) -> Result<Vec<CompletionCandidate>> {
    let checkpoints = crate::client::recovery::checkpoints(paths, workspace).await?;
    Ok(checkpoint_candidates(&checkpoints.unwrap_or_default()))
}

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

pub(super) async fn running_demos(
    paths: &CommandPaths,
    workspace: SpaceSelector,
) -> Result<Vec<CompletionCandidate>> {
    let demos = crate::client::demos::running(paths, Some(workspace), DemoUse::Watch).await?;
    Ok(demo_candidates(&demos))
}

pub(in crate::cli::completion) fn demo_candidates(demos: &[Running]) -> Vec<CompletionCandidate> {
    (demos.iter())
        .map(|demo| {
            let help = demo.kind.to_string();
            CompletionCandidate::new(demo.launch.name.clone()).help(Some(help.into()))
        })
        .collect()
}
