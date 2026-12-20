use anyhow::{Context as _, Result};
use shoal_protocol::links::issue::Claim;
use shoal_protocol::reach::Question;
use shoal_protocol::space_names::SpaceSelector;

use crate::cli::args::workspace::WorktreeAddArgs;
use crate::cli::context::{CommandContext, Context};
use crate::cli::ui::{self, Acting, Fallback};
use crate::client::preparation::Preparing;
use crate::client::workspaces::AddedWorktree;
use crate::forge::items::reference::ItemInput;
use crate::model::Workspace;
use crate::protocol::{CreationOptions, ItemContext};

impl crate::cli::leaf::LeafCommand for WorktreeAddArgs {
    const PATH: &'static [&'static str] = &["worktree", "add"];
    const EFFECT: crate::cli::leaf::Effect = crate::cli::leaf::Effect::Action;
    type Output = Workspace;
}

pub(super) async fn add(
    ctx: &CommandContext<WorktreeAddArgs>,
    args: WorktreeAddArgs,
) -> Result<i32> {
    // A supplied branch fails before the space picker opens.
    if let Some(branch) = &args.branch {
        shoal_refs::check_branch_name(branch)?;
    }
    let base = ui::current_space_text(ctx, args.base.clone()).await?;
    let space = ui::maybe_space_of(ctx, args.space).await?;
    let acting = adding();
    let space = ui::select_space(ctx, space, Fallback::Picker(&acting)).await?;
    let branch = branch_name(ctx, &space, args.branch, args.issue.clone()).await?;
    let added = AddedWorktree {
        space,
        branch,
        base,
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
            (super::create::set_up(ctx, preparing).await?, true)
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
    let branch = workspace.branch().map_or("", |branch| branch.as_str());
    let mut text = format!(
        "{} added worktree w{number} on {branch} at {}",
        workspace.name,
        workspace.path.display()
    );
    if agent_restarts {
        text.push_str(". The agent will restart in the worktree after this turn");
    }
    ctx.emit(&text, workspace)?;
    Ok(0)
}

/// Runs the setup of `workspace`, a held worktree, unless `skip_setup`.
async fn set_up_held(
    ctx: &CommandContext<WorktreeAddArgs>,
    workspace: Workspace,
    skip_setup: bool,
) -> Result<Option<Workspace>> {
    if skip_setup {
        return Ok(Some(workspace));
    }
    let set_up = shoal_workers::preparation::set_up_added(&ctx.paths, &**ctx, &workspace, true);
    Ok(Some(set_up.await?.finish(&ctx.paths, &**ctx).await?))
}

async fn branch_name(
    ctx: &Context,
    space: &SpaceSelector,
    branch: Option<String>,
    issue: Option<ItemInput>,
) -> Result<String> {
    if let Some(branch) = branch {
        return Ok(branch);
    }
    let issue = match issue {
        Some(issue) => issue,
        None => linked_issue(ctx, space).await?,
    };
    let context = ItemContext::space(space.clone());
    Ok(super::issues::load(ctx, context, issue)
        .await?
        .branch_name())
}

async fn linked_issue(ctx: &Context, space: &SpaceSelector) -> Result<ItemInput> {
    let spaces = crate::client::spaces::list(&ctx.paths, Question::Control).await?;
    let linked = (spaces.find(space))
        .and_then(|space| Some(space.links.issue()?.url.clone()))
        .context(
            "name the new worktree's branch, or pass --issue or link the space's issue first",
        )?;
    Ok(linked.into())
}

fn adding() -> Acting {
    Acting::request(|space| {
        crate::client::workspaces::add_worktree(AddedWorktree {
            space,
            branch: "branch".into(),
            base: None,
            issue: None,
            claim: Claim::Sole,
            options: CreationOptions::default(),
            env: None,
        })
    })
}
