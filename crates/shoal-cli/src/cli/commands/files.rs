use crate::cli::args::coordination::{FilesAddArgs, FilesArgs, FilesCpArgs, FilesRmArgs};
use crate::cli::args::space_arg::SpaceArg;
use crate::cli::ui::Acting;
use crate::cli::{
    context::CommandContext,
    leaf::{Effect, LeafCommand, Prints},
};
use anyhow::{Result, ensure};
use shoal_protocol::reach::Question;

use crate::cli::{
    args::SpaceFilter,
    context::Context,
    output::{Palette, Style},
    ui::{self, Fallback},
};
use shoal_protocol::files::{AttachedFile, FileSource};
use shoal_protocol::space_names::SpaceSelector;

mod copying;
mod fetching;
mod menu;

pub(super) use copying::{Selection, copy};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Listing {
    /// A picker on a terminal, otherwise a list.
    Menu,
    Print,
    /// Only the paths of this machine's copies, fetching those another
    /// machine keeps.
    Paths,
}

impl LeafCommand for FilesArgs {
    const PATH: &'static [&'static str] = &["files"];
    const EFFECT: Effect = Effect::Read;
    type Output = Vec<AttachedFile>;
}

impl LeafCommand for FilesAddArgs {
    const PATH: &'static [&'static str] = &["files", "add"];
    const EFFECT: Effect = Effect::Action;
    type Output = Vec<AttachedFile>;
}

impl LeafCommand for FilesCpArgs {
    const PATH: &'static [&'static str] = &["files", "cp"];
    const EFFECT: Effect = Effect::Read;
    type Output = Vec<std::path::PathBuf>;
}

impl LeafCommand for FilesRmArgs {
    const PATH: &'static [&'static str] = &["files", "rm"];
    const EFFECT: Effect = Effect::Action;
    type Output = Vec<AttachedFile>;
}

pub(super) async fn list(
    ctx: &CommandContext<FilesArgs>,
    space: Option<SpaceSelector>,
    listing: Listing,
) -> Result<i32> {
    let menu = listing == Listing::Menu && ctx.interactive_output();
    let listing_files = showing();
    let space = ui::select_space(ctx, space, Fallback::CurrentDirectory(&listing_files)).await?;
    let files = crate::client::files::list(space.clone())
        .send(&ctx.paths)
        .await?;
    if menu {
        return menu::choose(ctx, space.clone(), &files).await;
    }
    let paths = listing == Listing::Paths;
    let files = match paths {
        true => kept_here(ctx, files).await?,
        false => files,
    };
    ctx.show(files, |files| {
        if paths {
            for path in files.iter().filter_map(AttachedFile::path) {
                outln!("{}", path.display());
            }
            return;
        }
        let now = crate::time::UnixTime::now();
        let rows = files.iter().map(|file| cells(file, now)).collect();
        for line in ui::aligned(rows, Palette::stdout(ctx.json)) {
            outln!("{line}");
        }
        if files.is_empty() {
            outln!("No files");
        }
    })?;
    Ok(0)
}

/// Fails on the first file it cannot fetch, so it never leaves one out.
async fn kept_here(ctx: &Context, files: Vec<AttachedFile>) -> Result<Vec<AttachedFile>> {
    let mut here = Vec::with_capacity(files.len());
    for file in files {
        here.push(fetching::kept_here(ctx, file).await?);
    }
    Ok(here)
}

/// Each file is checked before a workspace is picked.
pub(super) async fn add<C: Prints<Vec<AttachedFile>>>(
    ctx: &CommandContext<C>,
    space: Option<SpaceArg>,
    files: Vec<String>,
) -> Result<i32> {
    let files = super::send::attachments(&files)?;
    let adding = adding();
    let space = ui::maybe_space_of(ctx, space).await?;
    let space = ui::select_space(ctx, space, Fallback::CurrentDirectory(&adding)).await?;
    let added = crate::client::files::add(space.clone(), files)
        .send(&ctx.paths)
        .await?;
    show_added(ctx, added)
}

/// The daemon copies the files, from whichever machine keeps them. The
/// source and the files it names are checked before a space is picked.
pub(super) async fn add_from(
    ctx: &CommandContext<FilesAddArgs>,
    from: ui::LookedUp,
    space: Option<ui::LookedUp>,
    names: Vec<String>,
    ids: Vec<i64>,
) -> Result<i32> {
    let from = from.selected(ctx).await?;
    check_selected(ctx, &from, &names, &ids).await?;
    let adding = adding_from();
    let space = ui::LookedUp::maybe_selected(space, ctx).await?;
    let space = ui::select_space(ctx, space, Fallback::CurrentDirectory(&adding)).await?;
    let added = crate::client::files::add_from(from, space, names, ids)
        .send(&ctx.paths)
        .await?;
    show_added(ctx, added)
}

fn show_added<C: Prints<Vec<AttachedFile>>>(
    ctx: &CommandContext<C>,
    added: Vec<AttachedFile>,
) -> Result<i32> {
    ctx.show(added, |added| {
        let now = crate::time::UnixTime::now();
        let rows = added.iter().map(|file| cells(file, now)).collect();
        for line in ui::aligned(rows, Palette::stdout(ctx.json)) {
            outln!("{line}");
        }
    })?;
    Ok(0)
}

/// Asks first for every workspace, or for one where an agent or command runs,
/// unless `yes`.
pub(super) async fn remove<C: Prints<Vec<AttachedFile>>>(
    ctx: &CommandContext<C>,
    filter: SpaceFilter,
    names: Vec<String>,
    ids: Vec<i64>,
    yes: bool,
) -> Result<i32> {
    // Names and records belong to one workspace or chat, so they offer no
    // choice of every workspace.
    let removing = removing();
    let space = if names.is_empty() && ids.is_empty() {
        ui::select_space_filter(ctx, filter, &removing).await?
    } else {
        let fallback = Fallback::CurrentDirectory(&removing);
        Some(ui::select_space(ctx, filter.space, fallback).await?)
    };
    if let Some(space) = &space
        && !(names.is_empty() && ids.is_empty())
    {
        check_selected(ctx, space, &names, &ids).await?;
    }
    if !yes && let Some(action) = confirmation(ctx, space.as_ref()).await? {
        ensure!(ui::confirm(ctx, &action, "--yes")?, "deletion canceled");
    }
    let deleted = crate::client::files::remove(space, names, ids)
        .send(&ctx.paths)
        .await?;
    let text = match deleted.len() {
        0 => "No files deleted".to_owned(),
        1 => "Deleted 1 file".to_owned(),
        n => format!("Deleted {n} files"),
    };
    ctx.emit(&text, deleted)?;
    Ok(0)
}

/// Refuse a space whose files the caller cannot list, and names and
/// records its files do not have, before asking anything; the daemon checks
/// again as it acts.
async fn check_selected(
    ctx: &Context,
    space: &SpaceSelector,
    names: &[String],
    ids: &[i64],
) -> Result<()> {
    let files = crate::client::files::list(space.clone())
        .send(&ctx.paths)
        .await?;
    let missing = shoal_protocol::files::missing_selection(&files, names, ids);
    ensure!(
        missing.is_empty(),
        "no attached file {}",
        missing.join(", ")
    );
    Ok(())
}

async fn confirmation(ctx: &Context, space: Option<&SpaceSelector>) -> Result<Option<String>> {
    let Some(space) = space else {
        return Ok(Some(
            "Delete the attached files of every workspace without a running agent or command, \
             and of every removed space"
                .into(),
        ));
    };
    Ok(running_space(ctx, space)
        .await?
        .map(|name| format!("An agent or command runs in {name}. Delete its attached files")))
}

async fn running_space(ctx: &Context, selector: &SpaceSelector) -> Result<Option<String>> {
    let spaces = crate::client::spaces::list(&ctx.paths, Question::Control).await?;
    Ok(
        match spaces
            .find(selector)
            .map(crate::model::Space::into_workspace)
        {
            Some(Ok(workspace)) => workspace
                .space_state
                .live()
                .then(|| workspace.name.to_string()),
            Some(Err(chat)) => chat.space_state.live().then(|| chat.name.into()),
            None => None,
        },
    )
}

fn cells(file: &AttachedFile, now: crate::time::UnixTime) -> [ui::Cell; 7] {
    let expiry = file
        .expires_at
        .map(|expires_at| format!("until {}", expires_at.local_minutes()));
    [
        (file.name.clone(), Some(Style::Heading)),
        (file.title.clone().unwrap_or_default(), None),
        (ui::size_label(file.bytes), None),
        (source_label(file.source).into(), None),
        (file.created_at.local_ago(now), Some(Style::Muted)),
        (expiry.unwrap_or_default(), Some(Style::Warning)),
        (file.copy.label(), Some(Style::Muted)),
    ]
}

fn source_label(source: FileSource) -> &'static str {
    match source {
        FileSource::Message => "message",
        FileSource::Added => "added",
        FileSource::Result => "result",
        FileSource::Alert => "alert",
        FileSource::Thread => "thread",
        FileSource::Handoff => "handoff",
    }
}

pub(super) fn showing() -> Acting {
    Acting::request(crate::client::files::list)
}

/// The files decide nothing of which spaces it reaches.
pub(super) fn adding() -> Acting {
    Acting::request(|space| crate::client::files::add(space, Vec::new()))
}

/// The space that takes another space's files may run on any machine, as
/// one whose files are listed may: the request goes to the machine of the
/// files it copies, so it names no picked space to judge.
pub(super) fn adding_from() -> Acting {
    Acting::request(crate::client::files::list)
}

pub(super) fn removing() -> Acting {
    Acting::request(|space| crate::client::files::remove(Some(space), Vec::new(), Vec::new()))
}
