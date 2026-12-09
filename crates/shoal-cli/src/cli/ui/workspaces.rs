//! Choosing the workspace a command acts on: the named one, the current
//! one, or one from a picker.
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
    model::{HiddenSpaces, Workspace},
    workspace_context::{self, ScopeOrder},
};
use shoal_protocol::hub::directory::Offered;
use shoal_protocol::space_names::SpaceSelector;

/// How to choose a workspace when the command line names none.
#[derive(Clone, Copy)]
pub enum Fallback<'a> {
    /// Use the worktree containing the current directory, else open the
    /// picker, which offers the spaces that what the command does with the
    /// picked one reaches.
    CurrentDirectory(&'a Acting),
    /// Use only the current workspace; never open a picker.
    CurrentDirectoryOnly,
    /// Use the space the caller's scope belongs to, a workspace or a chat,
    /// else the current workspace; never open a picker. Agent hooks report
    /// for the agent's own space wherever its shell has moved, such as into
    /// a child workspace.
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
/// a chat named to it, which it refuses, stays out of its history.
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
        Resolution::Picker(workspaces, acting) => {
            SpaceSelector::Id(pick_workspace(ctx, workspaces, WORKSPACE, acting).await?)
        }
    })
}

pub async fn explicit_workspace(ctx: &Context, selector: SpaceSelector) -> Result<SpaceSelector> {
    if recent::is_previous(&selector) {
        Ok(SpaceSelector::Id(recent::previous(ctx).await?))
    } else {
        Ok(selector)
    }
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
        match resolve_workspace(ctx, filter.space, Fallback::CurrentDirectory(acting)).await? {
            Resolution::Named(selector) => Some(selector),
            Resolution::Current(id) => Some(SpaceSelector::Id(id)),
            Resolution::Picker(workspaces, acting) => {
                (pick_workspace_or_all(ctx, workspaces, acting).await?).map(SpaceSelector::Id)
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
    let mut entries = workspace_entries(ctx, workspaces, true, &offers).await;
    entries.extend(elsewhere_entries(ctx, Offered::Workspaces, &offers));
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
    /// No workspace is explicit or current; the user picks among these, for
    /// what the command does with the picked one.
    Picker(Vec<Workspace>, &'a Acting),
}

pub(super) async fn resolve_workspace<'a>(
    ctx: &Context,
    explicit: Option<SpaceSelector>,
    fallback: Fallback<'a>,
) -> Result<Resolution<'a>> {
    if let Some(selector) = explicit {
        return Ok(Resolution::Named(explicit_workspace(ctx, selector).await?));
    }
    // A scoped caller lists its own workspace first, then the workspaces
    // split from it, which the current directory selects.
    let workspaces = crate::client::spaces::list(&ctx.paths, Question::Control)
        .await?
        .into_workspaces();
    let order = match fallback {
        Fallback::OwnSpace => ScopeOrder::BeforeDirectory,
        Fallback::CurrentDirectory(_) | Fallback::CurrentDirectoryOnly => {
            ScopeOrder::AfterDirectory
        }
    };
    if let Some(workspace) =
        workspace_context::current(&workspaces, order, ctx.workspace_scoping())?
    {
        return Ok(Resolution::Current(workspace.id.clone()));
    }
    match fallback {
        // A picker offers every workspace the caller reads, which the
        // daemon judges by what the command asks of the one picked.
        Fallback::CurrentDirectory(acting) => {
            let read = crate::client::spaces::list(&ctx.paths, Question::Read).await?;
            Ok(Resolution::Picker(read.into_workspaces(), acting))
        }
        Fallback::CurrentDirectoryOnly | Fallback::OwnSpace => Err(NoCurrentWorkspace.into()),
    }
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
    let mut entries = workspace_entries(ctx, workspaces, true, &offers).await;
    entries.extend(elsewhere_entries(ctx, Offered::Workspaces, &offers));
    ensure!(!entries.is_empty(), "{NO_WORKSPACE}");
    require_argument(ctx, "workspace", argument)?;
    Ok(SpaceId::from(pick(ctx, "Workspace> ", entries)?))
}

const NO_WORKSPACE: &str = "no workspace this command takes";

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
    let entries = workspace_entries(ctx, workspaces, true, &offers).await;
    ensure!(!entries.is_empty(), "{NO_WORKSPACE}");
    require_argument(ctx, "workspace", argument)?;
    Ok(SpaceId::from(pick(ctx, "Workspace> ", entries)?))
}

/// The picker entries for `workspaces`, as `offers` judges them, starting
/// with their state markers when `markers` says.
pub(super) async fn workspace_entries(
    ctx: &Context,
    workspaces: Vec<Workspace>,
    markers: bool,
    offers: &Offers,
) -> Entries {
    offered_entries(workspaces, offers, Palette::stderr(ctx.json), markers)
}

/// Workspaces the command would act on come first; those it would refuse
/// follow with the reason in place of their status, and hidden ones and
/// those without what it acts on are left out.
fn offered_entries(
    mut workspaces: Vec<Workspace>,
    offers: &Offers,
    palette: Palette,
    markers: bool,
) -> Entries {
    HiddenSpaces::Left.retain(&mut workspaces);
    let mut rows = workspaces
        .into_iter()
        .filter_map(|w| match offers.shown(&w.id)? {
            Shown::Taken => Some((None, w)),
            Shown::Refused(reason) => Some((Some(reason.to_owned()), w)),
        })
        .collect::<Vec<_>>();
    rows.sort_by_key(|(refusal, _)| refusal.is_some());
    let (statuses, workspaces): (Vec<_>, Vec<_>) = rows
        .into_iter()
        .map(|(refusal, w)| {
            let status = ListStatus::of(&w);
            let cell = match refusal {
                Some(refusal) => (refusal, Some(Style::Muted)),
                None => status_cell(status),
            };
            ((status, cell), w)
        })
        .unzip();
    let labels = rows_with_status(&workspaces, &[], statuses, palette, picker_width(), markers);
    workspaces
        .into_iter()
        .map(|w| w.id.into())
        .zip(labels)
        .collect()
}

#[cfg(test)]
mod tests;
