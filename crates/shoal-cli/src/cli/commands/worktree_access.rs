use anyhow::Result;
use shoal_protocol::model::{
    Access, GivenAccess, ListedWorktree, WorktreeAccessor, WorktreeHold, WorktreeRef,
    WorktreeSelector,
};
use shoal_protocol::removal::{WorktreeGoes, WorktreeRelease};
use shoal_protocol::space_names::SpaceSelector;

use crate::cli::{
    args::workspace::{WorktreeLsArgs, WorktreeReadArgs, WorktreeReleaseArgs, WorktreeWriteArgs},
    context::CommandContext,
    leaf::{Effect, LeafCommand, Prints},
    output::{Palette, Style},
    ui::{self, Fallback},
};
use crate::client::spaces;

impl LeafCommand for WorktreeReadArgs {
    const PATH: &'static [&'static str] = &["worktree", "read"];
    const EFFECT: Effect = Effect::Action;
    type Output = Box<GivenAccess>;
}

impl LeafCommand for WorktreeWriteArgs {
    const PATH: &'static [&'static str] = &["worktree", "write"];
    const EFFECT: Effect = Effect::Action;
    type Output = Box<GivenAccess>;
}

impl LeafCommand for WorktreeReleaseArgs {
    const PATH: &'static [&'static str] = &["worktree", "release"];
    const EFFECT: Effect = Effect::Action;
    type Output = WorktreeRelease;
}

impl LeafCommand for WorktreeLsArgs {
    const PATH: &'static [&'static str] = &["worktree", "ls"];
    const EFFECT: Effect = Effect::Read;
    type Output = Vec<ListedWorktree>;
}

/// The access `worktree read` or `write` asks for.
pub(super) struct Asked {
    pub(super) worktree: Option<WorktreeSelector>,
    pub(super) space: Option<SpaceSelector>,
    pub(super) access: Access,
    pub(super) hold: Option<WorktreeHold>,
}

impl From<WorktreeReadArgs> for Asked {
    fn from(args: WorktreeReadArgs) -> Self {
        Self {
            worktree: args.worktree,
            space: args.space,
            access: Access::Read,
            hold: args.hold.then_some(WorktreeHold {
                reason: args.reason,
            }),
        }
    }
}

impl From<WorktreeWriteArgs> for Asked {
    fn from(args: WorktreeWriteArgs) -> Self {
        Self {
            worktree: args.worktree,
            space: args.space,
            access: Access::Write,
            hold: (!args.no_hold).then_some(WorktreeHold {
                reason: args.reason,
            }),
        }
    }
}

pub(super) async fn set<C: Prints<Box<GivenAccess>>>(
    ctx: &CommandContext<C>,
    asked: Asked,
) -> Result<i32> {
    let verb = match asked.access {
        Access::Read => "Read",
        Access::Write => "Write",
    };
    let found = ui::worktree_for(ctx, asked.worktree, verb).await?;
    let space = ui::select_space(ctx, asked.space, Fallback::OwnSpace).await?;
    let worktree = WorktreeSelector::Id(found.id);
    let given = (spaces::set_worktree_access(space, worktree, asked.access, asked.hold))
        .send(&ctx.paths)
        .await?;
    ctx.show(given, |given| outln!("{}", given_text(given)))?;
    Ok(0)
}

pub(super) async fn release(
    ctx: &CommandContext<WorktreeReleaseArgs>,
    args: WorktreeReleaseArgs,
) -> Result<i32> {
    let found = ui::worktree_for(ctx, args.worktree, "Release").await?;
    let space = ui::select_space(ctx, args.space, Fallback::OwnSpace).await?;
    let worktree = WorktreeSelector::Id(found.id.clone());
    let released = (spaces::release_worktree(space, worktree))
        .send(&ctx.paths)
        .await?;
    ctx.emit(&released_text(&found, released), released)?;
    Ok(0)
}

pub(super) async fn list(ctx: &CommandContext<WorktreeLsArgs>) -> Result<i32> {
    let listed = spaces::list_worktrees().send(&ctx.paths).await?;
    ctx.show(listed, |listed| {
        for line in listing(listed, Palette::stdout(ctx.json)) {
            outln!("{line}");
        }
    })?;
    Ok(0)
}

fn given_text(given: &GivenAccess) -> String {
    let accessor = &given.accessor;
    let verb = match accessor.access {
        Access::Read => "reads",
        Access::Write => "writes",
    };
    let held = match &accessor.hold {
        None => String::new(),
        Some(WorktreeHold { reason: None }) => " and holds it".to_owned(),
        Some(WorktreeHold {
            reason: Some(reason),
        }) => format!(" and holds it: {reason}"),
    };
    let worktree = &given.worktree;
    format!(
        "Space {} {verb} {} at {}{held}.",
        accessor.label(),
        worktree.label(),
        worktree.path.display()
    )
}

fn released_text(worktree: &WorktreeRef, released: WorktreeRelease) -> String {
    let label = worktree.label();
    let restore = format!("Run `shoal restore w{}` to bring it back", worktree.number);
    match released {
        WorktreeRelease::Kept => format!("The space no longer has access to {label}."),
        WorktreeRelease::Removed(WorktreeGoes::Now) => {
            format!("No other space kept {label}, so Shoal removed it for every space. {restore}.")
        }
        WorktreeRelease::Removed(WorktreeGoes::AfterTurn | WorktreeGoes::Shortly) => format!(
            "No other space kept {label}, so Shoal removes it for every space once the agent working there moves out. {restore}."
        ),
        WorktreeRelease::MovesOut => format!(
            "The space works in {label}, so it moves into its repository's checkout once its agent's turn ends, and then lets {label} go."
        ),
    }
}

fn listing(listed: &[ListedWorktree], palette: Palette) -> Vec<String> {
    let rows = (listed.iter())
        .flat_map(|listed| listed.accessors.iter())
        .map(accessor_row)
        .collect();
    let mut rows = ui::aligned(rows, palette).into_iter();
    let mut lines = Vec::new();
    for listed in listed {
        lines.push(heading(&listed.worktree, palette));
        for _ in &listed.accessors {
            lines.push(format!("  {}", rows.next().unwrap_or_default()));
        }
    }
    lines
}

fn heading(worktree: &WorktreeRef, palette: Palette) -> String {
    let number = palette.paint(Style::Heading, format!("w{}", worktree.number));
    let at = match &worktree.branch {
        Some(branch) => format!("{branch} at {}", worktree.path.display()),
        None => worktree.path.display().to_string(),
    };
    format!("{number} {}", palette.paint(Style::Muted, at))
}

fn accessor_row(accessor: &WorktreeAccessor) -> [ui::Cell; 3] {
    let access = match (accessor.access, accessor.works_there) {
        (Access::Read, false) => "reads",
        (Access::Write, false) => "writes",
        (Access::Read, true) => "reads, works there",
        (Access::Write, true) => "writes, works there",
    };
    let hold = match &accessor.hold {
        None => String::new(),
        Some(WorktreeHold { reason: None }) => "holds".to_owned(),
        Some(WorktreeHold {
            reason: Some(reason),
        }) => format!("holds: {reason}"),
    };
    [
        (accessor.label(), None),
        (access.to_owned(), Some(Style::Muted)),
        (hold, Some(Style::Muted)),
    ]
}

#[cfg(test)]
mod tests;
