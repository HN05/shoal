//! What a start reports of the workspace a launch recorded, and how a
//! creation without an agent enters it.
use crate::cli::{context::CommandContext, leaf::Prints};
use crate::client::output::starts;
use anyhow::Result;

use super::prepared;
use crate::{
    cli::{
        commands::{
            links, queued_agents,
            start::{self, StartOptions},
        },
        context::Context,
        output::{Palette, Style},
    },
    client::preparation::{Preparing, Unprepared},
    model::QueueEntry,
    protocol::{
        ConfigTarget,
        operations::{Prepared, StartedWorkspace},
    },
    state::QueueState,
};
use shoal_protocol::config::modes::ModeName;
use shoal_protocol::launches::Launch;
use shoal_protocol::protocol::{Launched, Started};
use shoal_protocol::space_names::SpaceSelector;
use shoal_workers::starts::{Starting, finish_workspace};

/// `None` where the caller follows the preparation itself, as an agent's
/// creation does.
pub(in crate::cli::commands) async fn enter_created<C: Prints<starts::Started>>(
    ctx: &CommandContext<C>,
    launch: &Launch,
    started: &StartedWorkspace,
) -> Result<Option<i32>> {
    // A new workspace's worktree may not exist yet, so its repository's
    // settings place it, as they place a start's.
    let workspace = &started.workspace;
    let target = match started.reused {
        true => ConfigTarget::Space(SpaceSelector::id(&workspace.id)),
        false => ConfigTarget::Repository(workspace.repository().into()),
    };
    let settings = &shoal_workers::settings::of(&ctx.paths, target).await?;
    let terminal = start::terminal(ctx, &StartOptions::default());
    let mode = (launch.mode.clone()).unwrap_or(ModeName::DEFAULT);
    let created = crate::launches::placing::Start {
        launch,
        mode: &mode,
        agent: None,
        issue_linked: false,
    };
    // A workspace's shell leaves nothing to the daemon's background start.
    let calling = crate::launches::placing::Calling {
        terminal: &terminal,
        starts_in_its_terminal: !crate::env::is_scoped(),
        background_refused: None,
    };
    let placing = crate::launches::placing::placing(settings, calling, created)?;
    let Some(attach) = placing.attach else {
        return Ok(None);
    };
    links::print_warnings(&started.warnings);
    let placed = shoal_workers::starts::Placed {
        space: Box::new((*started.workspace).clone().into()),
        operation: started.operation.clone(),
        entry: started.entry.clone(),
        new_workspace: !started.reused,
    };
    let code = shoal_workers::starts::run(ctx, placed, attach).await?;
    Ok(Some(code))
}

/// Report once the workspace is recorded, or with `wait` once its preparation
/// ends, unless the preparation waits for other work or disk space, which
/// leaves nothing to follow yet.
pub(in crate::cli::commands) async fn report_launched<C: Prints<starts::Started>>(
    ctx: &CommandContext<C>,
    launched: Launched,
    (wait, agent): (bool, Option<crate::agent::Agent>),
) -> Result<i32> {
    let worker = matches!(launched.start, Started::Worker);
    let follows = wait
        && matches!(
            launched.start,
            Started::Preparing {
                operation: Some(_),
                ..
            }
        );
    let machine = launched.machine.clone();
    let started = prepared::workspace_start(launched)?;
    match (worker, follows, machine) {
        (true, ..) => report_worker(ctx, started),
        (false, true, Some(machine)) => follow_elsewhere(ctx, started, &machine).await,
        (false, true, None) => follow_workspace(ctx, started, agent).await,
        (false, false, _) => report_workspace(ctx, started),
    }
}

async fn follow_elsewhere<C: Prints<starts::Started>>(
    ctx: &CommandContext<C>,
    started: StartedWorkspace,
    machine: &str,
) -> Result<i32> {
    let reused = started.reused;
    let Prepared { workspace, agent } = prepared_on(ctx, started, Some(machine)).await?;
    ctx.prepared(&workspace, reused)?;
    match agent {
        Some(entry) => start::report_queued_in(ctx, Some(&workspace.name), &entry),
        None => Ok(0),
    }
}

/// It neither enters the workspace nor offers a retry, which act on its
/// worktree; a failure names what shows and retries it.
pub(in crate::cli::commands) async fn prepared_on(
    ctx: &Context,
    started: StartedWorkspace,
    machine: Option<&str>,
) -> Result<Prepared> {
    let preparing = Preparing::follow(&ctx.paths, started).await?;
    match shoal_workers::preparation::follow(&ctx.paths, ctx, preparing).await? {
        Ok(prepared) => Ok(prepared),
        Err(Unprepared {
            workspace, failure, ..
        }) => {
            let number = workspace.number;
            let there = machine.map(|machine| format!(" on machine {machine}"));
            Err(crate::following::error(failure).context(format!(
                "preparing {}{} failed; `shoal status {number}` shows it, and `shoal setup {number}` retries it",
                workspace.name,
                there.unwrap_or_default()
            )))
        }
    }
}

async fn follow_workspace<C: Prints<starts::Started>>(
    ctx: &CommandContext<C>,
    started: StartedWorkspace,
    agent: Option<crate::agent::Agent>,
) -> Result<i32> {
    let entry = started.entry.clone();
    let preparing = crate::client::preparation::Preparing::follow(&ctx.paths, started).await?;
    let finished = finish_workspace(ctx, preparing, agent.as_ref(), false).await?;
    let Some(Prepared { workspace, .. }) = finished else {
        return Ok(1);
    };
    let Some(entry) = entry else {
        return Ok(0);
    };
    let entry = match queued_agents::current(ctx, &entry).await? {
        Some(entry) => entry,
        // It left the queue once its agent started.
        None => QueueEntry {
            state: QueueState::Starting,
            position: None,
            ..*entry
        },
    };
    start::report_queued_in(ctx, Some(&workspace.name), &entry)
}

fn report_worker<C: Prints<starts::Started>>(
    ctx: &CommandContext<C>,
    started: StartedWorkspace,
) -> Result<i32> {
    let StartedWorkspace {
        workspace, entry, ..
    } = started;
    ctx.show(starts::Started::from((*workspace).clone()), |_| ())?;
    match entry {
        Some(entry) => start::report_queued_in(ctx, Some(&workspace.name), &entry),
        None => Ok(0),
    }
}

pub(super) fn report_workspace<C: Prints<starts::Started>>(
    ctx: &CommandContext<C>,
    started: StartedWorkspace,
) -> Result<i32> {
    links::print_warnings(&started.warnings);
    let StartedWorkspace {
        workspace,
        reused,
        entry,
        ..
    } = started;
    let name = Palette::stdout(ctx.json).paint(Style::Heading, &workspace.name);
    let text = recorded_line(&workspace, &name, reused);
    ctx.emit(&text, starts::Started::from((*workspace).clone()))?;
    match entry {
        Some(entry) => start::report_queued_in(ctx, None, &entry),
        None => Ok(0),
    }
}

/// What a start says of the workspace it recorded, `reused` or created,
/// shown as `name`: `Created workspace 84, api, on branch api at /work/api`.
fn recorded_line(workspace: &crate::model::Workspace, name: &str, reused: bool) -> String {
    format!(
        "{} workspace {}, {name}, {}",
        if reused { "Opened" } else { "Created" },
        workspace.number,
        location_phrase(workspace),
    )
}

/// Where the workspace's worktree is, for messages: `on branch <branch> at
/// <path>`, or `at <commit> in <path>` with what a workspace at a commit was
/// made for.
pub(in crate::cli::commands) fn location_phrase(workspace: &crate::model::Workspace) -> String {
    use crate::model::Head;
    let path = workspace.path.display();
    match &workspace.head {
        Head::Branch(branch) => format!("on branch {branch} at {path}"),
        Head::Commit(at) => format!("at {} in {path}", at.label()),
    }
}

#[cfg(test)]
mod tests;
