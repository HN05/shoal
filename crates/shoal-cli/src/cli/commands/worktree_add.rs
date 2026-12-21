use std::path::PathBuf;

use anyhow::{Result, ensure};
use shoal_ids::checkpoint_numbers::CheckpointNumber;
use shoal_protocol::links::issue::Claim;

use crate::cli::args::create::CopyArgs;
use crate::cli::args::workspace::{CopiedFrom, WorktreeAddArgs};
use crate::cli::context::{CommandContext, Context};
use crate::cli::ui;
use crate::client::workspaces::AddedWorktree;
use crate::client::{connection::CommandPaths, preparation::Preparing};
use crate::model::Workspace;
use crate::protocol::{CopySource, CreationOptions, WorktreeStart};

impl crate::cli::leaf::LeafCommand for WorktreeAddArgs {
    const PATH: &'static [&'static str] = &["worktree", "add"];
    const EFFECT: crate::cli::leaf::Effect = crate::cli::leaf::Effect::Action;
    type Output = Workspace;
}

pub(super) async fn add(
    ctx: &CommandContext<WorktreeAddArgs>,
    args: WorktreeAddArgs,
) -> Result<i32> {
    if let Some(branch) = &args.branch {
        shoal_refs::check_branch_name(branch)?;
    }
    let adopted = (args.adopt.clone())
        .map(|path| super::repositories::absolute(ctx, path))
        .transpose()?;
    if let Some(path) = &adopted
        && let Some(workspace) =
            super::reclaiming::unverified_workspace_at(ctx, path, args.repo.as_deref()).await?
    {
        let workspace = super::reclaiming::reclaim(ctx, workspace).await?;
        let text = format!(
            "Reclaimed {} at {}",
            workspace.name,
            workspace.path.display()
        );
        ctx.emit(&text, workspace)?;
        return Ok(0);
    }
    let base = ui::current_space_text(ctx, args.base.clone()).await?;
    let space = ui::maybe_space_of(ctx, args.space).await?;
    let copied = copied(ctx, args.copy, args.checkpoint).await?;
    let repository = match args.repo {
        Some(repository) => Some(ui::named_repository(ctx, repository).await?),
        None => None,
    };
    let added = AddedWorktree {
        space,
        repository,
        directory: ui::current_directory()?,
        start: worktree_start((adopted, args.at, copied), args.branch, base),
        path: (args.path)
            .map(|path| super::repositories::absolute(ctx, path))
            .transpose()?,
        git_profile: args.git_profile,
        issue: args.issue,
        claim: Claim::confirmed(args.yes),
        options: CreationOptions {
            skip_setup: args.skip_setup,
            ..Default::default()
        },
        env: Some(crate::env::without_secrets(&ctx.env)),
    };
    let started = super::claims::claimed(ctx, added.claim, async |claim| {
        let added = crate::client::workspaces::add_worktree(AddedWorktree {
            claim,
            ..added.clone()
        });
        ctx.progress("Adding the worktree", added.send(&ctx.paths))
            .await
    })
    .await?;
    super::links::print_warnings(&started.warnings);
    let (workspace, agent_restarts) = match started.operation {
        Some(_) => {
            let preparing = Preparing::follow(&ctx.paths, started).await?;
            (set_up(ctx, preparing).await?, true)
        }
        None => (
            set_up_held(ctx, *started.workspace, args.skip_setup).await?,
            false,
        ),
    };
    let Some(workspace) = workspace else {
        return Ok(1);
    };
    let number = workspace.repository.worktree.number;
    let head = match &workspace.head {
        shoal_protocol::model::Head::Branch(branch) => format!("on {branch}"),
        shoal_protocol::model::Head::Commit(at) => format!("at commit {}", at.label()),
    };
    let mut text = format!(
        "{} added worktree w{number} {head} in {}",
        workspace.name,
        workspace.path.display()
    );
    if agent_restarts {
        text.push_str(". The agent will restart in the worktree after this turn");
    }
    ctx.emit(&text, workspace)?;
    Ok(0)
}

/// Runs the setup of `workspace`, a held worktree, unless `skip_setup` or
/// it came ready, as an adopted worktree or a linked worktree's copy does,
/// whose files hold their outputs.
async fn set_up_held(
    ctx: &CommandContext<WorktreeAddArgs>,
    workspace: Workspace,
    skip_setup: bool,
) -> Result<Option<Workspace>> {
    if skip_setup || workspace.state != crate::state::WorkspaceState::Preparing {
        return Ok(Some(workspace));
    }
    let set_up = shoal_workers::preparation::set_up_added(&ctx.paths, &**ctx, &workspace, true);
    Ok(Some(set_up.await?.finish(&ctx.paths, &**ctx).await?))
}

/// What a worktree copies: a workspace, or a linked worktree Shoal does
/// not own.
enum Copied {
    Space(CopySource),
    Linked(PathBuf),
}

/// What `copy` names, with the workspace's `checkpoint`; `None` when
/// they ask for no copy. A workspace is the one named, else the current
/// one, else one picked.
async fn copied(
    ctx: &CommandContext<WorktreeAddArgs>,
    copy: Option<Option<CopiedFrom>>,
    checkpoint: Option<CheckpointNumber>,
) -> Result<Option<Copied>> {
    let space = match copy {
        Some(Some(CopiedFrom::Path(path))) => {
            ensure!(
                checkpoint.is_none(),
                "{} is a linked worktree, which keeps no checkpoints; leave out --checkpoint",
                path.display()
            );
            let path = super::repositories::absolute(ctx, path)?;
            return Ok(Some(Copied::Linked(path)));
        }
        Some(Some(CopiedFrom::Space(space))) => Some(Some(space)),
        Some(None) => Some(None),
        None => None,
    };
    let args = CopyArgs {
        copy: space,
        checkpoint,
    };
    let copied = super::copies::source(ctx, args).await?;
    Ok(copied.map(Copied::Space))
}

/// Where the worktree starts: at the adopted worktree, at the revision `at`
/// names, from a copy, else on a new branch from `base`. `branch` names a
/// new branch.
fn worktree_start(
    (adopted, at, copied): (Option<PathBuf>, Option<String>, Option<Copied>),
    branch: Option<String>,
    base: Option<String>,
) -> WorktreeStart {
    match (adopted, at, copied) {
        (Some(path), _, _) => WorktreeStart::Adopt(path),
        (None, Some(revision), _) => WorktreeStart::At(revision),
        (None, None, Some(Copied::Space(source))) => WorktreeStart::Copy { source, branch },
        (None, None, Some(Copied::Linked(path))) => WorktreeStart::CopyLinked { path, branch },
        (None, None, None) => WorktreeStart::Branch { branch, base },
    }
}

async fn set_up(
    ctx: &Context,
    preparing: Preparing<'_, CommandPaths>,
) -> Result<Option<Workspace>> {
    let prepared =
        match shoal_workers::preparation::follow_setup(&ctx.paths, ctx, preparing).await? {
            Some(set_up) => set_up.finish_queuing(&ctx.paths, ctx, None).await?,
            None => return Ok(None),
        };
    Ok(Some(*prepared.workspace))
}
