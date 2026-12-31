pub mod delivery;
pub mod edits;
mod input;
pub mod plan;
pub mod refused_calls;
pub mod subagents;
pub mod turns;
pub mod worktrees;

use shoal_protocol::reach::Question;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};

use crate::{
    caller::Caller,
    model::Workspace,
    scoping::Scoping,
    workspace_context::{self, NoCurrentWorkspace, ScopeOrder},
};
use shoal_protocol::space_names::SpaceSelector;

async fn own_space(caller: Caller<'_>, explicit: Option<SpaceSelector>) -> Result<SpaceSelector> {
    if let Some(space) = explicit {
        return Ok(space);
    }
    if let Some(chat) = crate::env::own_space_without_worktree(caller.env) {
        return Ok(SpaceSelector::Id(chat));
    }
    own_workspace(caller).await
}

/// Hooks report for the agent's own workspace wherever its shell has moved,
/// such as into a child workspace.
async fn own_workspace(caller: Caller<'_>) -> Result<SpaceSelector> {
    let scoping = caller.workspace_scoping();
    if scoping == Scoping::Scoped
        && let Some(own) = crate::env::own_workspace(caller.env)
    {
        return Ok(SpaceSelector::Id(own));
    }
    let workspaces = crate::client::spaces::list(caller.paths, Question::Control)
        .await?
        .into_workspaces();
    match workspace_context::current(&workspaces, ScopeOrder::BeforeDirectory, scoping)? {
        Some(workspace) => Ok(SpaceSelector::id(&workspace.id)),
        None => Err(NoCurrentWorkspace.into()),
    }
}

fn enclosing<'a>(workspaces: &'a [Workspace], directory: &Path) -> Result<&'a Workspace> {
    Workspace::innermost(workspaces, &canonical(directory))
        .with_context(|| format!("{} is in no Shoal workspace", directory.display()))
}

/// Resolves symlinks as workspace records hold paths, and keeps a path that
/// does not exist as given.
fn canonical(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_owned())
}

/// Claude Code and Codex read `additionalContext` for the event named in the
/// hook input; without one, the context is plain text.
fn output(input: &str, context: &str) -> String {
    let event = serde_json::from_str::<serde_json::Value>(input)
        .ok()
        .and_then(|input| input["hook_event_name"].as_str().map(str::to_owned));
    match event {
        Some(event) => serde_json::json!({
            "hookSpecificOutput": {"hookEventName": event, "additionalContext": context}
        })
        .to_string(),
        None => context.to_owned(),
    }
}

#[cfg(test)]
mod tests;
