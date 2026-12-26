use shoal_ids::space_ids::SpaceId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_protocol::reach::Question;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, ensure};
use shoal_workers::history::{self, History, keeps_history};

use crate::{
    cli::{context::Context, ui::current_directory},
    model::{Space, Spaces},
};
use shoal_protocol::space_names::SpaceSelector;

pub fn is_previous(selector: &SpaceSelector) -> bool {
    *selector == SpaceSelector::Previous
}

/// The space the command last acted on other than the current workspace
/// and the space this process runs in.
pub async fn previous(ctx: &Context) -> Result<SpaceId> {
    let spaces = crate::client::spaces::list(&ctx.paths, Question::Control).await?;
    previous_among(ctx, &spaces, &[])
}

/// [`previous`] among `spaces` and `elsewhere`, other joined machines'
/// spaces, for a command that returns only to some.
pub fn previous_among(ctx: &Context, spaces: &Spaces, elsewhere: &[SpaceId]) -> Result<SpaceId> {
    let command = command(ctx)?;
    let current = history::current(spaces, &ctx.env, ctx.workspace_scoping())?;
    let listed: Vec<&SpaceId> = (spaces.iter().map(|space| &space.id))
        .chain(elsewhere)
        .collect();
    let current: Vec<&SpaceId> = current.iter().collect();
    History::load(&ctx.paths)
        .previous(command, &listed, &current)
        .with_context(|| format!("no previous space for `shoal {command}`"))
}

/// The history the command keeps, outside workspace processes, which keep
/// none.
fn command(ctx: &Context) -> Result<&str> {
    let command = ctx
        .recent
        .as_deref()
        .context("this command does not accept - for a previous space")?;
    ensure!(
        keeps_history(&ctx.paths),
        "workspace processes have no previous space"
    );
    Ok(command)
}

pub async fn record(ctx: &Context, selector: &SpaceSelector) {
    record_where(ctx, selector, |_| true).await;
}

/// [`record`] for a command that acts only on the spaces `accepts` takes,
/// so one it refuses stays out of its history.
pub async fn record_where(
    ctx: &Context,
    selector: &SpaceSelector,
    accepts: impl Fn(&Space) -> bool,
) {
    if let Some(command) = ctx.recent.as_deref() {
        history::remember(&ctx.paths, command, selector, accepts).await;
    }
}

/// The worktree a shell's last `shoal cd` left, other than the one the
/// current directory is in.
pub async fn previous_worktree(ctx: &Context) -> Result<WorktreeId> {
    let current = worktree_at(ctx, current_directory()?).await;
    let listed = crate::client::spaces::list_worktrees()
        .send(&ctx.paths)
        .await?;
    let reached: Vec<&WorktreeId> = listed.iter().map(|listed| &listed.worktree.id).collect();
    History::load(&ctx.paths)
        .previous_worktree(&reached, current.as_ref())
        .context("no previous worktree for `shoal cd -`; name one, as w12")
}

/// Remember that a shell's `shoal cd` moves from the current directory to
/// `entered`, for [`previous_worktree`].
pub async fn record_worktree_move(ctx: &Context, entered: &Path) {
    if !keeps_history(&ctx.paths) {
        return;
    }
    let left = worktree_at(ctx, current_directory().ok().flatten()).await;
    let entered = worktree_at(ctx, Some(entered.to_owned())).await;
    history::record_worktree_move(&ctx.paths, left.as_ref(), entered.as_ref());
}

/// None when no worktree contains `directory`, or the lookup fails: the
/// history only saves typing a worktree.
async fn worktree_at(ctx: &Context, directory: Option<PathBuf>) -> Option<WorktreeId> {
    let found = crate::client::spaces::find_worktree(&ctx.paths, None, Some(directory?));
    Some(found.await.ok()??.id)
}
