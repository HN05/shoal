mod lines;
mod render;
mod reported;

use crate::cli::{
    args::{PageArgs, space::StatusArgs},
    context::CommandContext,
    leaf::{Effect, LeafCommand},
};
use crate::client::output::status::Statuses;
use crate::forge::items::reference::{ItemInput, ItemRef};
use anyhow::{Context as _, Result, ensure};
use shoal_ids::repository_ids::RepositoryNumber;
use shoal_protocol::status::{SpaceDetail, SpaceStatus, StatusAnswer};
use shoal_selectors::{Current, Kind, Query, Selector};

use self::render::render_status;
use crate::client::{output::status::StatusView, transcripts};
use crate::{
    cli::{commands::service, context::Context, output::Palette, ui},
    forge::IssueInput,
    model::SpaceTarget,
    protocol::ConfigTarget,
};
use shoal_protocol::space_names::SpaceSelector;

impl LeafCommand for StatusArgs {
    const PATH: &'static [&'static str] = &["status"];
    const EFFECT: Effect = Effect::Read;
    type Output = Statuses;
}

pub(in crate::cli::commands) async fn status(
    ctx: &CommandContext<StatusArgs>,
    space: Option<String>,
    item: Option<String>,
    page: &PageArgs,
) -> Result<i32> {
    if let (Some(query), None) = (lines_query(ctx, space.as_deref()).await?, &item) {
        let context = space_here(ctx).await?;
        lines::show(ctx, query, context, page).await?;
        return Ok(0);
    }
    let Some(target) = status_target(space.as_deref(), item)? else {
        let space = space.as_deref().map(SpaceSelector::parse).transpose()?;
        let space = match space {
            // A named space needs no picker.
            Some(space) => ui::select_space(ctx, Some(space), ui::Fallback::OwnSpace).await?,
            None => match space_here(ctx).await? {
                Some(space) => space,
                None => return service::shoal_status(ctx).await,
            },
        };
        match crate::client::spaces::status(space)
            .send(&ctx.paths)
            .await?
        {
            StatusAnswer::Live(status) => {
                let status = status_view(ctx, *status).await;
                ctx.show(status, |status| render_status(status, ctx.json))?;
            }
            StatusAnswer::Reported(reported) => reported::show(ctx, *reported)?,
        }
        return Ok(0);
    };
    show_found(ctx, target).await?;
    Ok(0)
}

async fn show_found(ctx: &CommandContext<StatusArgs>, target: SpaceTarget) -> Result<()> {
    let found = crate::client::spaces::find_spaces(&ctx.paths, target).await?;
    ui::warn_left_out(&found);
    ctx.show(found.spaces, |spaces| {
        for line in ui::found_lines(spaces, Palette::stdout(ctx.json)) {
            outln!("{line}");
        }
    })
}

/// What `text` names one line per entity of, where a current entity of
/// another kind than a space resolves to its selector.
async fn lines_query(ctx: &Context, text: Option<&str>) -> Result<Option<Query>> {
    let current = text.and_then(shoal_selectors::Current::parse).transpose()?;
    let Some(current) =
        current.filter(|current| !matches!(current, Current::Space | Current::Parent))
    else {
        return lines_of(text);
    };
    let mut selector = ui::current_selector(ctx, current).await?;
    if selector.kind() == Kind::Space {
        return Ok(None);
    }
    // The daemon names an item of the current repository without it, which
    // the lines' request, sent without a space, could not tell.
    if let Selector::Pr(item) | Selector::Issue(item) | Selector::Ci(item) = &mut selector
        && item.repository.is_none()
    {
        let repository = ui::current_selector(ctx, Current::Repository).await?;
        item.repository = owned_by(repository);
    }
    Ok(Some(Query::One(selector)))
}

fn owned_by(repository: Selector) -> Option<RepositoryNumber> {
    match repository {
        Selector::Repository(number) => Some(number),
        _ => None,
    }
}

/// What `text` names one line per entity of: a set, or one entity of
/// another kind than a space. A selector refused for why it names none;
/// none for other text, such as a URL or a space's number or ID.
fn lines_of(text: Option<&str>) -> Result<Option<Query>> {
    let Some(text) = text else {
        return Ok(None);
    };
    match Query::parse(text) {
        Ok(Query::One(selector)) if selector.kind() == Kind::Space => Ok(None),
        Ok(query) => Ok(Some(query)),
        Err(refusal) if !text.contains("://") && text.contains([':', '/']) => Err(refusal.into()),
        Err(_) => Ok(None),
    }
}

/// None outside every space, or without a daemon. A daemon whose request slots
/// are full refuses that lookup but still answers its status, which tells why,
/// so a failed lookup is none too.
async fn space_here(ctx: &Context) -> Result<Option<SpaceSelector>> {
    if crate::cli::client::status(&ctx.paths).await?.is_none() {
        return Ok(None);
    }
    match ui::space_here(ctx).await {
        Ok(space) => Ok(space),
        Err(error) => {
            eprintln!("warning: cannot tell which space this runs in: {error:#}");
            Ok(None)
        }
    }
}

/// Another machine that runs the space keeps its sessions and transcripts.
async fn status_view(ctx: &Context, status: SpaceStatus) -> StatusView {
    if status.machine.is_some() {
        return StatusView {
            status,
            sessions: Vec::new(),
            sessions_error: None,
            transcripts: Vec::new(),
            transcripts_error: None,
        };
    }
    let (sessions, sessions_error) = listed(sessions(ctx, &status.space).await);
    let id = status.space.id().to_owned();
    let (transcripts, transcripts_error) =
        listed(transcripts::space_transcripts(&ctx.paths, id, &ctx.env).await);
    StatusView {
        status,
        sessions: sessions
            .into_iter()
            .map(crate::terminal::Session::output)
            .collect(),
        sessions_error,
        transcripts,
        transcripts_error,
    }
}

fn listed<T>(found: Result<Vec<T>>) -> (Vec<T>, Option<String>) {
    match found {
        Ok(found) => (found, None),
        Err(error) => (Vec::new(), Some(format!("{error:#}"))),
    }
}

async fn sessions(ctx: &Context, space: &SpaceDetail) -> Result<Vec<crate::terminal::Session>> {
    let target = match space {
        SpaceDetail::Workspace(status) => {
            ConfigTarget::Space(SpaceSelector::id(&status.workspace.id))
        }
        SpaceDetail::Chat { chat } => ConfigTarget::chat(chat),
    };
    let settings = shoal_workers::settings::of(&ctx.paths, target).await?;
    let places = crate::client::places::places(&ctx.paths, SpaceSelector::id(space.id()));
    let places = places.await?;
    crate::terminal::sessions(
        &settings,
        &crate::terminal::Recorded::space(&places.executions, &places.places),
    )
    .await
}

/// An item's URL finds the spaces that link it, and a resource the
/// workspaces that hold it.
fn status_target(first: Option<&str>, item: Option<String>) -> Result<Option<SpaceTarget>> {
    if first == Some("resource") {
        return Ok(Some(SpaceTarget::Resource {
            name: item.context("resource needs a pool or member name")?,
        }));
    }
    ensure!(item.is_none(), "only resource takes a name after it");
    let Some(first) = first.filter(|first| IssueInput::parse(first) == IssueInput::Url) else {
        return Ok(None);
    };
    let url: ItemRef = first.parse()?;
    let kind = url.kind();
    let input = ItemInput::Url(url);
    Ok(Some(SpaceTarget::Item { kind, input }))
}

#[cfg(test)]
mod tests;
