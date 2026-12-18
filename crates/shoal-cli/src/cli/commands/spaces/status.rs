mod lines;

use crate::cli::{
    args::{PageArgs, space::StatusArgs},
    context::CommandContext,
    leaf::{Effect, LeafCommand},
};
use crate::client::output::status::Statuses;
use crate::forge::items::reference::{ItemInput, ItemRef};
use anyhow::{Context as _, Result, ensure};
use shoal_selectors::{Current, Kind, Query, Selector};

use crate::{
    cli::{commands::service, context::Context, output::Palette, ui},
    forge::IssueInput,
    model::SpaceTarget,
};
use shoal_ids::space_ids::SpaceNumber;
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
        let query = Query::One(Selector::Space(space_number(ctx, space).await?));
        lines::show(ctx, query, None, page).await?;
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

/// The number of the space `space` names. The resolver reads a number as
/// given, and gives a task's space a line too; another selector names a
/// space that the daemon locates first.
async fn space_number(ctx: &Context, space: SpaceSelector) -> Result<SpaceNumber> {
    Ok(match space {
        SpaceSelector::Number(number) => number,
        space => crate::client::spaces::locate(&ctx.paths, space)
            .await?
            .number(),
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
    let selector = ui::current_selector(ctx, current).await?;
    Ok((selector.kind() != Kind::Space).then_some(Query::One(selector)))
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
