use crate::cli::{
    args::changes::{BaseClearArgs, BaseSetArgs, BranchBaseArgs},
    context::CommandContext,
    leaf::{Effect, LeafCommand, Prints},
};
use anyhow::{Result, bail, ensure};
use shoal_protocol::events::text::short_ref;
use shoal_protocol::reach::Question;

use crate::client::output::workspaces::Bases;
use crate::{
    cli::{
        args::changes::BaseCommand,
        context::Context,
        text::Text,
        ui::{self, Acting},
    },
    model::{Located, RefWorktree, SpaceRef, Workspace, WorkspaceRef, WrittenWorktree},
    refusal::{Reason, Refusal},
};
use shoal_protocol::space_names::SpaceSelector;

impl LeafCommand for BranchBaseArgs {
    const PATH: &'static [&'static str] = &["branch", "base"];
    const EFFECT: Effect = Effect::Read;
    type Output = Bases;
}

impl LeafCommand for BaseSetArgs {
    const PATH: &'static [&'static str] = &["branch", "base", "set"];
    const EFFECT: Effect = Effect::Action;
    type Output = Bases;
}

impl LeafCommand for BaseClearArgs {
    const PATH: &'static [&'static str] = &["branch", "base", "clear"];
    const EFFECT: Effect = Effect::Action;
    type Output = Bases;
}

pub(super) async fn run(ctx: Context, mut args: BranchBaseArgs) -> Result<i32> {
    let command = args.command.take();
    let acting = basing(command.as_ref());
    match command {
        Some(BaseCommand::Set(set)) => {
            let ctx = ctx.typed(&set);
            let workspace = ui::given_space(&ctx, set.workspace, set.by_item).await?;
            show(&ctx, workspace, Some(Change::Set(set.base)), acting).await
        }
        Some(BaseCommand::Clear(clear)) => {
            let ctx = ctx.typed(&clear);
            let workspace = ui::given_space(&ctx, clear.workspace, clear.by_item).await?;
            show(&ctx, workspace, Some(Change::Clear), acting).await
        }
        None => {
            let ctx = ctx.typed(&args);
            let workspace = ui::given_space(&ctx, args.workspace, args.by_item).await?;
            show(&ctx, workspace, None, acting).await
        }
    }
}

async fn show<C: Prints<Bases>>(
    ctx: &CommandContext<C>,
    workspace: Option<SpaceSelector>,
    change: Option<Change>,
    acting: Acting,
) -> Result<i32> {
    // A base that names nothing is refused before a picker opens.
    let change = match change {
        Some(Change::Set(Some(base))) => {
            Some(Change::Set(ui::current_space_text(ctx, Some(base)).await?))
        }
        change => change,
    };
    let target = ui::choose_worktree(ctx, workspace, &acting).await?;
    let workspace = match change {
        Some(change) => change.apply(ctx, target).await?,
        None => {
            crate::client::workspaces::inspect(target.workspace)
                .send(&ctx.paths)
                .await?
                .workspace
        }
    };
    ctx.show(Bases::of(&workspace), |_| {
        out!("{}", bases_text(&workspace))
    })?;
    Ok(0)
}

fn bases_text(workspace: &Workspace) -> String {
    let mut text = Text::default();
    if let Some(reference) = workspace.checkout.base_ref() {
        writeln!(text, "Base branch: {}", short_ref(reference));
    }
    if workspace.base_worktree.is_none() {
        writeln!(text, "No base worktree");
    }
    render(&mut text, workspace);
    text.into_string()
}

enum Change {
    Set(Option<String>),
    Clear,
}

impl Change {
    async fn apply(self, ctx: &Context, target: ui::WorktreeTarget) -> Result<Workspace> {
        let base = match self {
            Self::Set(Some(base)) => Some(base),
            Self::Set(None) => Some(pick(ctx, &target.workspace).await?),
            Self::Clear => None,
        };
        if target.needs_confirmation(ctx) {
            crate::client::workspaces::check_base(target.workspace.clone(), base.clone())
                .send(&ctx.paths)
                .await?;
        }
        target.confirm(ctx, "Change the branch base")?;
        crate::client::workspaces::set_base(target.workspace, base)
            .send(&ctx.paths)
            .await
    }
}

async fn find<'a>(
    ctx: &Context,
    workspaces: &'a [Workspace],
    selector: &SpaceSelector,
) -> Result<&'a Workspace> {
    if let Some(workspace) = (workspaces.iter()).find(|w| selector.selects(&w.id, w.number)) {
        return Ok(workspace);
    }
    match crate::client::spaces::locate(&ctx.paths, selector.clone()).await? {
        Located::Elsewhere { .. } => {
            bail!("{selector} runs on another machine, so name its base workspace")
        }
        Located::Here(_) => {
            Err(Refusal::new(Reason::NotFound, format!("no workspace {selector}")).into())
        }
    }
}

async fn pick(ctx: &Context, selector: &SpaceSelector) -> Result<String> {
    let workspaces = crate::client::spaces::list(&ctx.paths, Question::Control)
        .await?
        .into_workspaces();
    let workspace = find(ctx, &workspaces, selector).await?;
    let candidates: Vec<_> = workspaces
        .iter()
        .filter(|w| w.repository_id() == workspace.repository_id() && w.id != workspace.id)
        // A stack builds on its base's branch.
        .filter(|w| w.branch().is_some())
        .cloned()
        .collect();
    ensure!(
        !candidates.is_empty(),
        "no other workspace in this repository"
    );
    // No request names the base it builds on.
    let choosing = Acting::here(crate::client::workspaces::inspect);
    Ok(
        ui::pick_listed_workspace(ctx, candidates, "base", &choosing)
            .await?
            .into(),
    )
}

pub(super) fn render(out: &mut Text, workspace: &Workspace) {
    if let Some(base) = &workspace.base_worktree {
        writeln!(out, "Base worktree: {}", base.described());
    }
    if !workspace.stacked_worktrees.is_empty() {
        let stacked: Vec<_> = (workspace.stacked_worktrees.iter())
            .map(WrittenWorktree::described)
            .collect();
        writeln!(out, "Stacked worktrees: {}", stacked.join("; "));
    }
}

pub(super) fn describe_space(space: &SpaceRef) -> String {
    match &space.worktree {
        None => format!("{} (chat)", space.name),
        Some(RefWorktree {
            branch: Some(branch),
        }) if branch.as_str() != space.name.as_str() => format!("{} ({branch})", space.name),
        Some(RefWorktree { .. }) => space.name.to_string(),
    }
}

pub(super) fn describe(workspace: &WorkspaceRef) -> String {
    match &workspace.branch {
        Some(branch) if branch.as_str() != workspace.name.as_str() => {
            format!("{} ({branch})", workspace.name)
        }
        _ => workspace.name.to_string(),
    }
}

pub(super) fn basing(command: Option<&BaseCommand>) -> Acting {
    match command {
        Some(BaseCommand::Set(_)) => {
            Acting::request(|space| crate::client::workspaces::set_base(space, Some(String::new())))
        }
        Some(BaseCommand::Clear(_)) => {
            Acting::request(|space| crate::client::workspaces::set_base(space, None))
        }
        None => Acting::request(crate::client::workspaces::inspect),
    }
}

#[cfg(test)]
mod tests;
