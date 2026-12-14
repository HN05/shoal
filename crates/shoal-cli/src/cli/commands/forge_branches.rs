use crate::cli::args::changes::{BranchDeleteArgs, BranchLsArgs};
use crate::cli::{
    context::CommandContext,
    leaf::{Effect, LeafCommand},
};
use anyhow::Result;
use shoal_selectors::Selector;

use crate::cli::{args::changes::TargetRepo, commands::items::select_item_target};
use shoal_protocol::{branches::ListedBranch, space_names::SpaceSelector};

pub(super) struct MergedFilter {
    pub merged: bool,
    pub unmerged: bool,
}

impl MergedFilter {
    /// The merged state the daemon keeps; none keeps every branch.
    fn state(&self) -> Option<bool> {
        match (self.merged, self.unmerged) {
            (true, _) => Some(true),
            (_, true) => Some(false),
            _ => None,
        }
    }
}

impl LeafCommand for BranchLsArgs {
    const PATH: &'static [&'static str] = &["branch", "ls"];
    const EFFECT: Effect = Effect::Read;
    type Output = Vec<shoal_protocol::branches::ListedBranch>;
}

impl LeafCommand for BranchDeleteArgs {
    const PATH: &'static [&'static str] = &["branch", "delete"];
    const EFFECT: Effect = Effect::Action;
    type Output = Vec<shoal_protocol::branches::DeletedBranch>;
}

pub(super) async fn list(
    ctx: &CommandContext<BranchLsArgs>,
    space: Option<SpaceSelector>,
    repo: TargetRepo,
    filter: MergedFilter,
) -> Result<i32> {
    let listing = crate::cli::commands::items::in_context(|target| {
        crate::client::branches::list(target, None)
    });
    let target = select_item_target(ctx, space, repo.name, None, &listing).await?;
    let listing = crate::client::branches::list(target, filter.state()).send(&ctx.paths);
    let listed = ctx.progress("Reading branches", listing).await?;
    ctx.show(listed, |listed| render(listed))?;
    Ok(0)
}

pub(super) async fn delete(
    ctx: &CommandContext<BranchDeleteArgs>,
    space: Option<SpaceSelector>,
    repo: TargetRepo,
    branches: Vec<String>,
    force: bool,
) -> Result<i32> {
    let listing = crate::cli::commands::items::in_context(|target| {
        crate::client::branches::list(target, None)
    });
    let target = select_item_target(ctx, space, repo.name, None, &listing).await?;
    let deletion = shoal_protocol::branches::BranchDeletion::Named {
        branches: branches.into_iter().map(Into::into).collect(),
        force,
    };
    let deletion = crate::client::branches::delete(&ctx.paths, target, deletion);
    let deleted = ctx.progress("Deleting branches", deletion).await?;
    ctx.show(deleted, |deleted| {
        for branch in deleted {
            outln!("Deleted branch {} at {}", branch.name, branch.head.short());
        }
    })?;
    Ok(0)
}

fn render(listed: &[ListedBranch]) {
    if listed.is_empty() {
        outln!("No branches");
        return;
    }
    let width = (listed.iter())
        .map(|listed| shoal_text::width(listed.branch.name.as_str()))
        .max()
        .unwrap_or(0);
    for listed in listed {
        let branch = &listed.branch;
        let day = (branch.committed_at.as_deref())
            .map(|at| at.get(..10).unwrap_or(at))
            .unwrap_or("");
        let line = format!(
            "{}  {}  {day:10}  {:8}  {}",
            shoal_text::pad(branch.name.as_str(), width),
            branch.head.short(),
            merged(listed.merged),
            notes(listed).join("  "),
        );
        outln!("{}", line.trim_end());
    }
}

fn merged(merged: Option<bool>) -> &'static str {
    match merged {
        Some(true) => "merged",
        Some(false) => "unmerged",
        None => "unknown",
    }
}

fn notes(listed: &ListedBranch) -> Vec<String> {
    let mut notes = Vec::new();
    if listed.default {
        notes.push("default".to_owned());
    }
    if listed.branch.protected {
        notes.push("protected".to_owned());
    }
    notes.extend((listed.open_prs.iter()).map(|number| number.selector().to_string()));
    if let Some(space) = &listed.space {
        let (number, name) = (space.number, &space.name);
        notes.push(format!(
            "space {number} {name} ({})",
            space.state.as_str(),
            number = Selector::from(number)
        ));
    }
    notes
}
