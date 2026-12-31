use shoal_ids::space_ids::SpaceId;
use shoal_protocol::reach::Question;

use anyhow::{Result, ensure};

use super::{
    Acting, Entries, elsewhere_entries,
    offers::{Offers, Shown},
    pick, picker_width, require_argument, rows_with_status, status_cell,
};
use crate::{
    cli::{
        args::SpaceFilter,
        context::Context,
        list_status::ListStatus,
        output::{Palette, Style},
        recent,
    },
    model::{HiddenSpaces, Space, Spaces, Workspace},
    scoping::Scoping,
    workspace_context,
};
use shoal_protocol::hub::directory::Offered;
use shoal_protocol::space_names::SpaceSelector;

#[derive(Clone, Copy)]
pub enum Fallback<'a> {
    /// The caller's own space, else a picker, which offers the spaces that
    /// what the command does with the picked one reaches.
    Picker(&'a Acting),
    /// Only the caller's own space; never a picker.
    OwnSpace,
}

pub use crate::workspace_context::NoCurrentWorkspace;

pub(in crate::cli) use crate::fsutil::current_dir::current_directory;

pub async fn select_workspace(
    ctx: &Context,
    explicit: Option<SpaceSelector>,
    fallback: Fallback<'_>,
) -> Result<SpaceSelector> {
    let workspace = choose_workspace(ctx, explicit, fallback).await?;
    record_workspace(ctx, &workspace).await;
    Ok(workspace)
}

/// Remember the workspace a command that acts only on workspaces selected;
/// a space without a worktree named to it, which it refuses, stays out of its
/// history.
pub(in crate::cli) async fn record_workspace(ctx: &Context, workspace: &SpaceSelector) {
    recent::record_where(ctx, workspace, |space| space.worktree().is_some()).await;
}

/// The workspace `select_workspace` selects, left out of the command's
/// history for a command that records it once it has acted.
pub async fn choose_workspace(
    ctx: &Context,
    explicit: Option<SpaceSelector>,
    fallback: Fallback<'_>,
) -> Result<SpaceSelector> {
    Ok(match resolve_workspace(ctx, explicit, fallback).await? {
        Resolution::Named(selector) => selector,
        Resolution::Current(id) => SpaceSelector::Id(id),
        Resolution::Picker(spaces, acting) => {
            let workspaces = spaces.into_workspaces();
            SpaceSelector::Id(pick_workspace(ctx, workspaces, WORKSPACE, acting).await?)
        }
    })
}

pub async fn explicit_workspace(ctx: &Context, selector: SpaceSelector) -> Result<SpaceSelector> {
    super::named_space(ctx, selector).await
}

/// `Some(workspace)` unless `--all` was passed or picked; the picker offers
/// every workspace after the individual ones.
pub async fn select_workspace_filter(
    ctx: &Context,
    filter: SpaceFilter,
    acting: &Acting,
) -> Result<Option<SpaceSelector>> {
    if filter.all {
        return Ok(None);
    }
    Ok(
        match resolve_workspace(ctx, filter.space, Fallback::Picker(acting)).await? {
            Resolution::Named(selector) => Some(selector),
            Resolution::Current(id) => Some(SpaceSelector::Id(id)),
            Resolution::Picker(spaces, acting) => {
                (pick_workspace_or_all(ctx, spaces.into_workspaces(), acting).await?)
                    .map(SpaceSelector::Id)
            }
        },
    )
}

async fn pick_workspace_or_all(
    ctx: &Context,
    workspaces: Vec<Workspace>,
    acting: &Acting,
) -> Result<Option<SpaceId>> {
    let offers = Offers::of(ctx, acting).await;
    let mut entries = space_entries(ctx, spaces_of(workspaces), &offers);
    entries.extend(elsewhere_entries(ctx, Offered::WithWorktree, &offers));
    entries.push((ALL_ID.to_owned(), ALL_WORKSPACES.to_owned()));
    require_argument(ctx, "workspace", WORKSPACE)?;
    let id = pick(ctx, "Workspace> ", entries)?;
    Ok((id != ALL_ID).then(|| SpaceId::from(id)))
}

pub const ALL_WORKSPACES: &str = "All workspaces";
/// The picker ID of the entry that stands for `--all`; no workspace has it.
pub(super) const ALL_ID: &str = "--all";

pub(super) enum Resolution<'a> {
    Named(SpaceSelector),
    Current(SpaceId),
    /// No space is explicit or current; the user picks among those of these
    /// the command offers, for what it does with the picked one.
    Picker(Spaces, &'a Acting),
}

pub(super) async fn resolve_workspace<'a>(
    ctx: &Context,
    explicit: Option<SpaceSelector>,
    fallback: Fallback<'a>,
) -> Result<Resolution<'a>> {
    if let Some(selector) = explicit {
        return Ok(Resolution::Named(explicit_workspace(ctx, selector).await?));
    }
    if let Some(id) = own_workspace(ctx).await? {
        return Ok(Resolution::Current(id));
    }
    match fallback {
        // A picker offers the spaces the caller reads, which the
        // daemon judges by what the command asks of the one picked.
        Fallback::Picker(acting) => {
            let read = crate::client::spaces::list(&ctx.paths, Question::Read).await?;
            Ok(Resolution::Picker(read, acting))
        }
        Fallback::OwnSpace => Err(NoCurrentWorkspace.into()),
    }
}

/// The workspace a scoped caller acts for, which it lists first; none for
/// the user, or for a process of a space without a worktree, whose list
/// starts with the workspaces below it.
async fn own_workspace(ctx: &Context) -> Result<Option<SpaceId>> {
    let scoping = ctx.workspace_scoping();
    if scoping == Scoping::Unscoped || crate::env::own_space_without_worktree(&ctx.env).is_some() {
        return Ok(None);
    }
    if let Some(own) = crate::env::own_workspace(&ctx.env) {
        return Ok(Some(own));
    }
    let workspaces = crate::client::spaces::list(&ctx.paths, Question::Control)
        .await?
        .into_workspaces();
    Ok(workspace_context::own(&workspaces, scoping).map(|workspace| workspace.id.clone()))
}

/// Always run the picker, including for scoped callers (whose list is filtered).
pub async fn workspace_picker(ctx: &Context, acting: &Acting) -> Result<SpaceId> {
    let spaces = crate::client::spaces::list(&ctx.paths, Question::Read).await?;
    pick_workspace(ctx, spaces.into_workspaces(), WORKSPACE, acting).await
}

const WORKSPACE: &str = "workspace";

/// Pick one of `workspaces`, or for a command that acts on them one of the
/// other joined machines' workspaces after them, for the command's
/// `argument`, the ID or value name that a refusal without a terminal
/// names.
pub async fn pick_workspace(
    ctx: &Context,
    workspaces: Vec<Workspace>,
    argument: &str,
    acting: &Acting,
) -> Result<SpaceId> {
    let offers = Offers::of(ctx, acting).await;
    let mut entries = space_entries(ctx, spaces_of(workspaces), &offers);
    entries.extend(elsewhere_entries(ctx, Offered::WithWorktree, &offers));
    ensure!(!entries.is_empty(), "{NO_WORKSPACE}");
    require_argument(ctx, "workspace", argument)?;
    Ok(SpaceId::from(pick(ctx, "Workspace> ", entries)?))
}

const NO_WORKSPACE: &str = "no workspace is available for this command";

/// Pick one of `workspaces`, which a command chose from this machine's
/// records, such as the workspaces another can build on, for the command's
/// `argument`, as the request `acting` sends judges them.
pub async fn pick_listed_workspace(
    ctx: &Context,
    workspaces: Vec<Workspace>,
    argument: &str,
    acting: &Acting,
) -> Result<SpaceId> {
    let offers = Offers::of(ctx, acting).await;
    let entries = space_entries(ctx, spaces_of(workspaces), &offers);
    ensure!(!entries.is_empty(), "{NO_WORKSPACE}");
    require_argument(ctx, "workspace", argument)?;
    Ok(SpaceId::from(pick(ctx, "Workspace> ", entries)?))
}

fn spaces_of(workspaces: Vec<Workspace>) -> Vec<Space> {
    workspaces.into_iter().map(Space::from).collect()
}

/// Spaces the command would act on come first; those it would refuse follow
/// with the reason in place of their status, and hidden ones and those
/// without what it acts on are left out.
pub(super) fn space_entries(ctx: &Context, spaces: Vec<Space>, offers: &Offers) -> Entries {
    offered_entries(spaces, offers, Palette::stderr(ctx.json))
}

fn offered_entries(mut spaces: Vec<Space>, offers: &Offers, palette: Palette) -> Entries {
    HiddenSpaces::Left.retain(&mut spaces);
    let mut rows = spaces
        .into_iter()
        .filter_map(|space| match offers.shown(&space.id)? {
            Shown::Taken => Some((None, space)),
            Shown::Refused(reason) => Some((Some(reason.to_owned()), space)),
        })
        .collect::<Vec<_>>();
    rows.sort_by_key(|(refusal, _)| refusal.is_some());
    let (statuses, spaces): (Vec<_>, Vec<_>) = rows
        .into_iter()
        .map(|(refusal, space)| {
            let status = ListStatus::of(&space);
            let cell = match refusal {
                Some(refusal) => (refusal, Some(Style::Muted)),
                None => status_cell(status),
            };
            ((status, cell), space)
        })
        .unzip();
    let labels = rows_with_status(&spaces, &[], statuses, palette, picker_width(), true);
    (spaces.into_iter())
        .map(|space| space.id.into())
        .zip(labels)
        .collect()
}

#[cfg(test)]
mod tests;
