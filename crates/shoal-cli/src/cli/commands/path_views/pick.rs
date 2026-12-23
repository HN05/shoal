use anyhow::{Context as _, Result, bail, ensure};
use shoal_protocol::entities::Entity;
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::status_lines::{StatusLine, StatusLines};
use shoal_protocol::view_rows::{ViewRow, ViewRows};
use shoal_selectors::{Entities, Path, Query, Selector};

use super::{Asked, request, show_requested};
use crate::cli::{
    args::items::ViewArgs,
    commands::view,
    context::{CommandContext, Context},
    internal,
    output::{Palette, Style},
    status_lines,
    ui::{self, Entries, Key, KeyBindings},
};
use crate::client::entity_views::{self, ViewRequest};
use crate::workers::Worker;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Chosen {
    View,
    Browse,
}

/// Has the user pick one of the entities `paths` reach, then shows it with
/// what the paths name of it.
pub(in crate::cli::commands) async fn show(
    ctx: &CommandContext<ViewArgs>,
    paths: Vec<Path>,
    asked: Asked,
) -> Result<i32> {
    ensure!(
        ctx.interactive(),
        "--pick needs a terminal; name one entity instead"
    );
    let request = request(ctx, paths, asked).await?;
    let choices = ctx.progress("Reading", entity_views::choices(&ctx.paths, &request));
    let choices = choices.await?;
    for note in &choices.partial {
        eprintln!("warning: {note}");
    }
    ensure!(!choices.rows.is_empty(), "there is nothing to pick");
    let (row, chosen) = pick(ctx, &choices, request.space.as_ref())?;
    match chosen {
        Chosen::View => {
            let paths = paths_of(&request.paths, row.selector);
            show_requested(ctx, &ViewRequest { paths, ..request }).await
        }
        Chosen::Browse => {
            let Entity::Item { url } = &row.entity else {
                bail!("{} has no page to open in the browser", row.selector);
            };
            view::open_urls(ctx, vec![url.to_string()])
        }
    }
}

fn pick<'a>(
    ctx: &Context,
    choices: &'a ViewRows,
    space: Option<&SpaceSelector>,
) -> Result<(&'a ViewRow, Chosen)> {
    let items = (choices.rows.iter()).any(|row| matches!(row.entity, Entity::Item { .. }));
    let bindings: &[_] = &[
        (Key::Enter, "view", Chosen::View),
        (Key::Ctrl('o'), "open in browser", Chosen::Browse),
    ];
    // Workspace processes cannot open the browser.
    let bindings = match items && !ctx.inherits_scope() {
        true => bindings,
        false => &bindings[..1],
    };
    // The preview names this executable, which a process started in a
    // deleted directory cannot find, so the picker opens without it then.
    let preview = internal::shell_command(&ctx.paths, Worker::EntityDetails { space }).ok();
    let picked = ui::pick_previewed_with_keys(
        ctx,
        "View> ",
        entries(&choices.rows),
        KeyBindings(bindings),
        preview.as_deref(),
    )?;
    let row = (choices.rows.iter())
        .find(|row| row.selector.to_string() == picked.id)
        .context("picked an entity that is not listed")?;
    Ok((row, picked.action))
}

/// Each entity's selector with its status line.
fn entries(rows: &[ViewRow]) -> Entries {
    let lines: Vec<StatusLine> = (rows.iter())
        .filter_map(|row| {
            Some(StatusLine {
                selector: row.selector,
                line: row.line.clone()?,
            })
        })
        .collect();
    let ids: Vec<String> = lines.iter().map(|line| line.selector.to_string()).collect();
    let lines = StatusLines {
        total: lines.len(),
        lines,
        next: None,
        partial: Vec::new(),
    };
    let labels = status_lines::render(&lines, Palette::picker());
    ids.into_iter().zip(labels).collect()
}

/// `paths` from the picked entity alone: the sections and properties of its
/// kind that they name, else the entity itself.
fn paths_of(paths: &[Path], picked: Selector) -> Vec<Path> {
    let kind = picked.kind();
    let mut from_picked: Vec<Path> = Vec::new();
    for path in paths.iter().filter(|path| path.kind() == Some(kind)) {
        let path = Path {
            entities: Entities::Query(Query::One(picked)),
            member: path.member.clone(),
        };
        if !from_picked.contains(&path) {
            from_picked.push(path);
        }
    }
    from_picked
}

/// The details of `entity` as [`pick`] previews them, in the space `space`.
/// One that cannot be read says why.
pub(in crate::cli::commands) async fn preview(
    ctx: &Context,
    entity: Selector,
    space: Option<SpaceSelector>,
) -> Result<i32> {
    let request = ViewRequest {
        paths: vec![Path {
            entities: Entities::Query(Query::One(entity)),
            member: None,
        }],
        space,
        ..ViewRequest::default()
    };
    let palette = Palette::picker();
    match entity_views::read(&ctx.paths, &request).await {
        Ok(views) => {
            for shown in &views.views {
                view::render_entity(shown, palette, false);
            }
        }
        Err(error) => outln!("{}", palette.paint(Style::Warning, format!("{error:#}"))),
    }
    Ok(0)
}

#[cfg(test)]
mod tests;
