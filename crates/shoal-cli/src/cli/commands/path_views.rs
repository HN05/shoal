use anyhow::Result;
use shoal_protocol::entities::Page;
use shoal_protocol::sections::Content;
use shoal_protocol::view_rows::{Layout, names_one_section};
use shoal_selectors::{Entities, Path, Query, Selector};

use crate::cli::{
    args::{PageArgs, items::ViewArgs, space_arg::SpaceArg},
    context::{CommandContext, Context},
    ui,
};
use crate::client::entity_views::{self, ViewRequest};
use crate::client::output::view::{Details, EntityView, SectionShown};

pub(super) mod live;
pub(super) mod pick;
mod render;
mod table;

/// What the user asks of `paths` beyond them.
pub(super) struct Asked {
    pub space: Option<SpaceArg>,
    pub repository: Option<String>,
    pub layout: Layout,
    pub limit: Option<u32>,
    pub after: Option<String>,
    pub comments: bool,
}

/// Exits 1 when a part of an entity could not be read; its error is in the
/// output.
pub(super) async fn show(
    ctx: &CommandContext<ViewArgs>,
    paths: Vec<Path>,
    asked: Asked,
) -> Result<i32> {
    let request = request(ctx, paths, asked).await?;
    show_requested(ctx, &request).await
}

async fn show_requested(ctx: &CommandContext<ViewArgs>, request: &ViewRequest) -> Result<i32> {
    let mut views = (ctx.progress("Reading", entity_views::read(&ctx.paths, request))).await?;
    for view in &mut views.views {
        with_own_sessions(ctx, view).await;
    }
    if !ctx.json {
        warn(partial(&views.partial, &views.views));
    }
    let failed = views.views.iter().any(EntityView::failed);
    ctx.show(views, |views| render::views(views, request, ctx.json))?;
    Ok(i32::from(failed))
}

async fn request(
    ctx: &CommandContext<ViewArgs>,
    paths: Vec<Path>,
    asked: Asked,
) -> Result<ViewRequest> {
    let space = match asked.space {
        Some(space) => Some(ui::space_of(ctx, space).await?),
        None => ui::space_here(ctx).await?,
    };
    // The user's terminal has no space, so its directory names the
    // repository of a bare item.
    let in_directory = space.is_none() && asked.repository.is_none();
    let mut resolved = Vec::with_capacity(paths.len());
    for path in paths {
        resolved.push(without_current(ctx, path, in_directory).await?);
    }
    let repository = match asked.repository {
        Some(repository) => Some(ui::named_repository(ctx, repository).await?),
        None => None,
    };
    let request = ViewRequest {
        space,
        repository,
        layout: asked.layout,
        comments: asked.comments,
        ..ViewRequest::default()
    };
    Ok(match names_one_section(&resolved) {
        true => ViewRequest {
            paths: resolved,
            limit: asked.limit,
            after: asked.after,
            ..request
        },
        false => ViewRequest {
            paths: resolved,
            page: Page {
                limit: Some(asked.limit.unwrap_or(PageArgs::LIMIT)),
                after: asked.after.as_deref().map(Selector::parse).transpose()?,
            },
            ..request
        },
    })
}

/// `path` with its current entity resolved where the command runs, and an
/// item that names no repository in the directory's where `in_directory`.
pub(super) async fn without_current(ctx: &Context, path: Path, in_directory: bool) -> Result<Path> {
    let selector = match path.entities {
        Entities::Current(current) => ui::current_selector(ctx, current).await?,
        Entities::Query(Query::One(selector)) => selector,
        Entities::Query(Query::Set(set)) => {
            let set = match set.from().filter(|_| in_directory) {
                Some(from) => set.starting(ui::in_current_repository(ctx, from).await?),
                None => set,
            };
            return Ok(Path {
                entities: Entities::Query(Query::Set(set)),
                ..path
            });
        }
    };
    path.check(selector.kind())?;
    let selector = match in_directory {
        true => ui::in_current_repository(ctx, selector).await?,
        false => selector,
    };
    Ok(Path {
        entities: Entities::Query(Query::One(selector)),
        ..path
    })
}

/// Adds what this machine finds of a space's sessions to its section of
/// them.
async fn with_own_sessions(ctx: &CommandContext<ViewArgs>, view: &mut EntityView) {
    let Some(Selector::Space(number)) = view.selector else {
        return;
    };
    for section in &mut view.sections {
        let SectionShown::Content(content) = &mut section.shown else {
            continue;
        };
        let Content::Sessions(sessions) = content.as_mut() else {
            continue;
        };
        let sessions = std::mem::take(sessions.as_mut());
        section.shown = match super::overview::sessions::view(ctx, number, sessions).await {
            Ok(sessions) => SectionShown::Sessions(Box::new(sessions)),
            Err(error) => SectionShown::Unread {
                error: format!("{error:#}"),
            },
        };
    }
}

/// Each source in `partial`, or of the details of `views`, that listed only
/// part of what shows, once.
fn partial<'a>(partial: &'a [String], views: &'a [EntityView]) -> Vec<&'a String> {
    let overviews = views.iter().filter_map(|view| match &view.details {
        Some(Details::Overview(overview)) => Some(&overview.partial),
        _ => None,
    });
    let mut notes = Vec::new();
    for note in partial.iter().chain(overviews.flatten()) {
        if !notes.contains(&note) {
            notes.push(note);
        }
    }
    notes
}

fn warn(notes: Vec<&String>) {
    for note in notes {
        eprintln!("{}", warning(note));
    }
}

fn warning(note: &str) -> String {
    format!("warning: {note}")
}

#[cfg(test)]
mod tests;
