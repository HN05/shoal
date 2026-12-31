use shoal_core::workers::Worker;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::reach::Question;
use std::collections::HashMap;

use anyhow::{Result, ensure};

use super::{
    Acting, Cell, Entries, elsewhere_entries,
    offers::Offers,
    pick, pick_many, pick_previewed, picker_width, require_argument, rows_with_status,
    workspaces::{
        ALL_ID, Fallback, NoCurrentWorkspace, Resolution, resolve_workspace, space_entries,
    },
};
use crate::client::output::resume::ResumableSpace;
use crate::{
    cli::{
        args::SpaceFilter,
        context::Context,
        list_status::{ListStatus, ListStatusStyle},
        output::Palette,
        recent,
    },
    client::connection::CommandPaths,
    model::Spaces,
    scoping::Scoping,
    workspace_context::{ScopeOrder, WorkspaceContext},
};
use shoal_protocol::hub::directory::{HubView, Offered};
use shoal_protocol::saved::SavedSummary;
use shoal_protocol::space_names::SpaceSelector;

/// The spaces a command that acts on several takes: those named, each once
/// and in order, otherwise the current workspace, otherwise those picked
/// among the spaces `offered` names, of this machine and, for a command that
/// acts on them, the other joined machines. It ends what it acts on, so it
/// never defaults to the space without a worktree it runs in. A name no
/// workspace has stays as given, for another space or the daemon's refusal.
pub async fn select_spaces(
    ctx: &Context,
    names: Vec<SpaceSelector>,
    offered: Offered,
    acting: &Acting,
) -> Result<Vec<SpaceSelector>> {
    let mut selected = named_workspaces(ctx, names).await?;
    if selected.is_empty() {
        selected = match resolve_workspace(ctx, None, Fallback::Picker(acting)).await? {
            Resolution::Named(selector) => vec![selector],
            Resolution::Current(id) => vec![SpaceSelector::Id(id)],
            Resolution::Picker(spaces, acting) => {
                require_argument(ctx, "spaces", SPACE)?;
                let entries = offered_entries(ctx, spaces, offered, acting).await;
                ensure!(!entries.is_empty(), "{NO_SPACE}");
                picked_ids(pick_many(ctx, "Spaces> ", entries)?)
            }
        };
    }
    for space in &selected {
        recent::record(ctx, space).await;
    }
    Ok(selected)
}

pub async fn named_spaces(ctx: &Context, names: Vec<SpaceSelector>) -> Result<Vec<SpaceSelector>> {
    let selected = named_workspaces(ctx, names).await?;
    for space in &selected {
        recent::record(ctx, space).await;
    }
    Ok(selected)
}

/// The workspaces `names` select, each once and in order by its ID, so a
/// workspace named both by its name and by its ID is acted on once. A name
/// no workspace has stays as given, for the daemon to refuse.
async fn named_workspaces(ctx: &Context, names: Vec<SpaceSelector>) -> Result<Vec<SpaceSelector>> {
    if names.is_empty() {
        return Ok(Vec::new());
    }
    let workspaces = crate::client::spaces::list(&ctx.paths, Question::Read)
        .await?
        .into_workspaces();
    let context = WorkspaceContext::from_directory(&workspaces, None);
    let mut selected = Vec::new();
    for name in names {
        let name = super::named_space(ctx, name).await?;
        let workspace =
            (context.resolve(Some(&name), Scoping::Unscoped, ScopeOrder::AfterDirectory))
                .map_or(name, |workspace| SpaceSelector::id(&workspace.id));
        if !selected.contains(&workspace) {
            selected.push(workspace);
        }
    }
    Ok(selected)
}

/// The spaces `shoal resume` picks without a space: the current workspace
/// when it is among the `resumable` spaces, else those picked among them,
/// then the spaces of the other machines in `elsewhere` with something to
/// resume, each naming its machine. `None`
/// without a terminal or anything to pick, which the caller lists instead.
pub async fn select_resumable(
    ctx: &Context,
    resumable: &[ResumableSpace],
    elsewhere: Option<HubView>,
) -> Result<Option<Vec<SpaceSelector>>> {
    if let Some(id) = current_workspace_id(ctx).await?
        && resumable.iter().any(|space| space.space.id == id)
    {
        return Ok(Some(vec![SpaceSelector::Id(id)]));
    }
    let mut entries = resumable_entries(ctx, resumable);
    let elsewhere = Offers::unjudged(elsewhere);
    entries.extend(elsewhere_entries(ctx, Offered::Resumable, &elsewhere));
    if entries.is_empty() || !ctx.interactive() {
        return Ok(None);
    }
    pick_many(ctx, "Spaces> ", entries).map(|picked| Some(picked_ids(picked)))
}

fn resumable_entries(ctx: &Context, resumable: &[ResumableSpace]) -> Entries {
    let (statuses, spaces): (Vec<_>, Vec<_>) = (resumable.iter())
        .map(|resumable| {
            let (text, unfinished) = self::resumable(resumable);
            let status = ListStatus::of(&resumable.space);
            let cell = resumable_status_cell(text, unfinished);
            ((status, cell), resumable.space.clone())
        })
        .unzip();
    let palette = Palette::stderr(ctx.json);
    let labels = rows_with_status(&spaces, &[], statuses, palette, picker_width(), false);
    (spaces.into_iter())
        .map(|space| space.id.into())
        .zip(labels)
        .collect()
}

/// What each space this process sees saved, in brief, by space; none when
/// the daemon cannot say, which only loses what the lists show.
pub async fn saved_summaries(paths: &CommandPaths) -> HashMap<SpaceId, SavedSummary> {
    let summaries = crate::client::saved::summaries(paths).await;
    let summaries = summaries.unwrap_or_default().into_iter();
    summaries
        .map(|summary| (summary.space.clone(), summary))
        .collect()
}

pub fn resumable(space: &ResumableSpace) -> (String, bool) {
    match (&space.failed_launch, &space.saved) {
        (Some(_), _) => ("launch failed".into(), true),
        (None, saved) => saved_status(saved.as_ref()).unwrap_or_default(),
    }
}

pub fn saved_status(summary: Option<&SavedSummary>) -> Option<(String, bool)> {
    let summary = summary?;
    let mut parts = (summary.agents.iter())
        .map(|agent| {
            agent
                .as_ref()
                .map_or_else(|| "agent".to_owned(), ToString::to_string)
        })
        .collect::<Vec<_>>();
    match summary.commands {
        0 => {}
        1 => parts.push("1 command".into()),
        n => parts.push(format!("{n} commands")),
    }
    Some((format!("stopped: {}", parts.join(", ")), summary.unfinished))
}

pub const NOTHING_TO_RESUME: &str = "nothing to resume";

fn resumable_status_cell(text: String, unfinished: bool) -> Cell {
    match unfinished {
        true => (text, Some(ListStatus::Stopped.style())),
        false => (text, None),
    }
}

pub async fn select_any_space(
    ctx: &Context,
    explicit: Option<SpaceSelector>,
    acting: &Acting,
) -> Result<SpaceSelector> {
    if let Some(own) = current_without_worktree(ctx, &explicit) {
        return Ok(SpaceSelector::Id(own));
    }
    select_offered(ctx, explicit, Fallback::Picker(acting), Offered::Spaces).await
}

/// The space a command acts on: the one `explicit` names, else the space
/// without a worktree this process runs in, else the one `fallback` chooses,
/// where a picker offers the [occupied](Offered::Occupied) spaces.
pub async fn select_space(
    ctx: &Context,
    explicit: Option<SpaceSelector>,
    fallback: Fallback<'_>,
) -> Result<SpaceSelector> {
    if let Some(own) = current_without_worktree(ctx, &explicit) {
        return Ok(SpaceSelector::Id(own));
    }
    select_offered(ctx, explicit, fallback, Offered::Occupied).await
}

/// The space this process acts for, never offering a picker: a scoped
/// caller's own; none for the user.
pub async fn space_here(ctx: &Context) -> Result<Option<SpaceSelector>> {
    if let Some(own) = current_without_worktree(ctx, &None) {
        return Ok(Some(SpaceSelector::Id(own)));
    }
    let Some(id) = current_workspace_id(ctx).await? else {
        return Ok(None);
    };
    let workspace = SpaceSelector::Id(id);
    recent::record(ctx, &workspace).await;
    Ok(Some(workspace))
}

async fn current_workspace_id(ctx: &Context) -> Result<Option<SpaceId>> {
    match resolve_workspace(ctx, None, Fallback::OwnSpace).await {
        Ok(Resolution::Current(id)) => Ok(Some(id)),
        Ok(Resolution::Named(_) | Resolution::Picker(..)) => Ok(None),
        Err(error) if error.is::<NoCurrentWorkspace>() => Ok(None),
        Err(error) => Err(error),
    }
}

async fn select_offered(
    ctx: &Context,
    explicit: Option<SpaceSelector>,
    fallback: Fallback<'_>,
    offered: Offered,
) -> Result<SpaceSelector> {
    let space = match resolve_workspace(ctx, explicit, fallback).await? {
        Resolution::Named(selector) => selector,
        Resolution::Current(id) => SpaceSelector::Id(id),
        Resolution::Picker(spaces, acting) => {
            SpaceSelector::Id(pick_space(ctx, spaces, offered, SPACE, acting).await?)
        }
    };
    recent::record(ctx, &space).await;
    Ok(space)
}

/// The space without a worktree this process runs in, for a command whose
/// target is not `explicit`: its directory names no space.
pub fn current_without_worktree(
    ctx: &Context,
    explicit: &Option<SpaceSelector>,
) -> Option<SpaceId> {
    if explicit.is_some() {
        return None;
    }
    crate::env::own_space_without_worktree(&ctx.env)
}

/// [`select_space`] for a command that also acts on every space: `None`
/// when `--all` was passed or picked.
pub async fn select_space_filter(
    ctx: &Context,
    filter: SpaceFilter,
    acting: &Acting,
) -> Result<Option<SpaceSelector>> {
    if filter.all {
        return Ok(None);
    }
    if current_without_worktree(ctx, &filter.space).is_some() {
        let space = select_space(ctx, filter.space, Fallback::Picker(acting)).await?;
        return Ok(Some(space));
    }
    Ok(
        match resolve_workspace(ctx, filter.space, Fallback::Picker(acting)).await? {
            Resolution::Named(selector) => Some(selector),
            Resolution::Current(id) => Some(SpaceSelector::Id(id)),
            Resolution::Picker(spaces, acting) => {
                (pick_space_or_all(ctx, spaces, acting).await?).map(SpaceSelector::Id)
            }
        },
    )
}

async fn pick_space_or_all(
    ctx: &Context,
    spaces: Spaces,
    acting: &Acting,
) -> Result<Option<SpaceId>> {
    let mut entries = offered_entries(ctx, spaces, Offered::Occupied, acting).await;
    entries.push((ALL_ID.to_owned(), ALL_SPACES.to_owned()));
    require_argument(ctx, "space", SPACE)?;
    let id = pick(ctx, "Space> ", entries)?;
    Ok((id != ALL_ID).then(|| SpaceId::from(id)))
}

const SPACE: &str = "space";

const ALL_SPACES: &str = "All spaces";

const NO_SPACE: &str = "no space is available for this command";

/// Pick one of the spaces `offered` names among `spaces`, or for a command
/// that acts on them one of the other joined machines', for the command's
/// `argument`. Returns the chosen space's ID.
pub async fn pick_space(
    ctx: &Context,
    spaces: Spaces,
    offered: Offered,
    argument: &str,
    acting: &Acting,
) -> Result<SpaceId> {
    let entries = offered_entries(ctx, spaces, offered, acting).await;
    ensure!(!entries.is_empty(), "{NO_SPACE}");
    require_argument(ctx, "space", argument)?;
    // The preview names this executable, which a process started in a
    // deleted directory cannot find, so the picker opens without it then.
    let picked = match crate::cli::internal::shell_command(&ctx.paths, Worker::SpaceOverview) {
        Ok(preview) => pick_previewed(ctx, "Space> ", entries, &preview)?,
        Err(_) => pick(ctx, "Space> ", entries)?,
    };
    Ok(SpaceId::from(picked))
}

async fn offered_entries(
    ctx: &Context,
    spaces: Spaces,
    offered: Offered,
    acting: &Acting,
) -> Entries {
    let offers = Offers::of(ctx, acting).await;
    let mut spaces = spaces.0;
    spaces.retain(|space| offered.offers_here(space));
    let mut entries = space_entries(ctx, spaces, &offers);
    entries.extend(elsewhere_entries(ctx, offered, &offers));
    entries
}

fn picked_ids(picked: Vec<String>) -> Vec<SpaceSelector> {
    picked
        .into_iter()
        .map(|id| SpaceSelector::Id(SpaceId::from(id)))
        .collect()
}
