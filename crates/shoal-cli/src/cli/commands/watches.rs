//! Saved watches: `watch --save`, `unwatch` and `view watches`.
use std::collections::BTreeSet;

use anyhow::{Result, ensure};
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::watches::{SavedWatch, WatchState, WatchedChange, WatchedChanges};
use shoal_selectors::Path;

use super::view::summarized;
use crate::cli::{
    args::{
        items::{ItemArgs, ItemWord, MorePaths, UnwatchArgs, ViewArgs, WatchArgs},
        space_arg::SpaceArg,
    },
    context::{CommandContext, Context},
    leaf::{Effect, LeafCommand},
    output::{Palette, Style},
    ui::{self, Cell},
};
use crate::client::{view_paths::ViewPlace, watches};

impl LeafCommand for UnwatchArgs {
    const PATH: &'static [&'static str] = &["unwatch"];
    const EFFECT: Effect = Effect::Action;
    type Output = Vec<SavedWatch>;
}

pub(super) async fn save(
    ctx: &CommandContext<WatchArgs>,
    items: ItemArgs,
    more: Vec<MorePaths>,
    on: Vec<WatchedChange>,
) -> Result<i32> {
    let on = match on.is_empty() {
        true => WatchedChanges::default(),
        false => WatchedChanges::try_from(BTreeSet::from_iter(on)).map_err(anyhow::Error::msg)?,
    };
    let (space, paths) = named(ctx, items, more, "watch --save").await?;
    let saved = watches::save(&ctx.paths, space, paths, on).await?;
    ctx.show(saved, |saved| {
        for watch in saved {
            outln!("Watching {} for {}", watch.path, changes(&watch.on));
        }
    })?;
    Ok(0)
}

pub(super) async fn end(
    ctx: &CommandContext<UnwatchArgs>,
    items: ItemArgs,
    more: Vec<MorePaths>,
) -> Result<i32> {
    let (space, paths) = named(ctx, items, more, "unwatch").await?;
    let ended = watches::end(&ctx.paths, space, paths).await?;
    ctx.show(ended, |ended| {
        for watch in ended {
            outln!("No longer watching {}", watch.path);
        }
    })?;
    Ok(0)
}

pub(super) async fn list(ctx: &CommandContext<ViewArgs>, space: Option<SpaceArg>) -> Result<i32> {
    let space = space_for(ctx, space).await?;
    let saved = watches::list(&ctx.paths, space).await?;
    ctx.show(saved, |saved| {
        for line in lines(saved, Palette::stdout(ctx.json)) {
            outln!("{line}");
        }
    })?;
    Ok(0)
}

/// The space whose watches a command acts on; none outside any, where they
/// are the user's.
async fn space_for(ctx: &Context, space: Option<SpaceArg>) -> Result<Option<SpaceSelector>> {
    match space {
        Some(space) => ui::space_of(ctx, space).await.map(Some),
        None => ui::space_here(ctx).await,
    }
}

/// The space whose watches `command` acts on, and the paths it names.
async fn named(
    ctx: &Context,
    items: ItemArgs,
    more: Vec<MorePaths>,
    command: &str,
) -> Result<(Option<SpaceSelector>, Vec<Path>)> {
    let space = space_for(ctx, items.space.clone()).await?;
    let mut paths = match &items.item {
        // Outside a space, no item is linked: a kind is every one of it.
        Some(ItemWord::Kind(kind)) if space.is_none() => {
            Path::parse_all(kind.selector_kind().prefix())?
        }
        item => {
            ensure!(
                item.is_some(),
                "{command} takes a path, such as pr42 or s21/pr"
            );
            let items = ItemArgs {
                item: item.clone(),
                space: space.clone().map(SpaceArg::from),
            };
            summarized::paths(ctx, &items, command).await?
        }
    };
    paths.extend(more.into_iter().flat_map(|more| more.0));
    let place = ViewPlace {
        space,
        repository: None,
        directory: ui::current_directory()?,
    };
    let whole = place.paths(&ctx.paths, paths).await?;
    Ok((place.space, whole))
}

fn changes(on: &WatchedChanges) -> String {
    match on.is_every() {
        true => "every change".to_owned(),
        false => on.to_string(),
    }
}

fn lines(watches: &[SavedWatch], palette: Palette) -> Vec<String> {
    if watches.is_empty() {
        return vec!["No saved watches".to_owned()];
    }
    let rows = (watches.iter()).map(row).collect();
    let mut lines = ui::aligned(rows, palette);
    for watch in watches.iter().filter(|watch| !watch.unread.is_empty()) {
        let unread = format!("{} could not read: {}", watch.path, watch.unread.join(", "));
        lines.push(palette.paint(Style::Warning, unread));
    }
    lines
}

fn row(watch: &SavedWatch) -> [Cell; 6] {
    let count = |count: usize, one: &str, many: &str| match count {
        1 => format!("1 {one}"),
        count => format!("{count} {many}"),
    };
    let style = match watch.state {
        WatchState::Active => None,
        WatchState::Suspended => Some(Style::Muted),
    };
    [
        (watch.path.to_string(), None),
        (changes(&watch.on), Some(Style::Muted)),
        (watch.state.as_str().to_owned(), style),
        (
            watch.members.map_or_else(
                || "not read yet".to_owned(),
                |members| count(members, "entity", "entities"),
            ),
            Some(Style::Muted),
        ),
        (
            match watch.pending {
                0 => String::new(),
                pending => format!("{} pending", count(pending, "change", "changes")),
            },
            Some(Style::Attention),
        ),
        (
            (watch.space.as_ref()).map_or_else(String::new, |space| format!("for {space}")),
            Some(Style::Muted),
        ),
    ]
}

#[cfg(test)]
mod tests;
