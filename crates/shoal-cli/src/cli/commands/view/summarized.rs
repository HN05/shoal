use anyhow::{Context as _, Result, bail};
use shoal_protocol::threads::ThreadNumber;
use shoal_selectors::{Entities, Path, Query, Selector, Set, SpaceItem};

use crate::cli::{
    args::items::{ItemArgs, ItemWord},
    commands::review,
    context::Context,
    ui::{self, Fallback},
};
use crate::forge::items::link::LinkKind;

/// The paths whose status lines sum up what `items` selects: an item, a
/// thread or a review by its selector, and a space's linked items as the
/// sets one step from it. A refusal names `flag`, which asked for them.
pub(in crate::cli::commands) async fn paths(
    ctx: &Context,
    items: &ItemArgs,
    flag: &str,
) -> Result<Vec<Path>> {
    let one = |selector| Ok(vec![whole(Query::One(selector))]);
    match &items.item {
        None => linked(ctx, items, &[LinkKind::Issue, LinkKind::Pr, LinkKind::Ci]).await,
        Some(ItemWord::Kind(kind)) => linked(ctx, items, &[*kind]).await,
        Some(ItemWord::Item(item)) => one(item.selector().with_context(|| {
            format!("{flag} takes an item's selector, such as pr42, not its URL")
        })?),
        Some(ItemWord::Thread(number)) => one(Selector::Thread(match *number {
            ThreadNumber::Full(number) => SpaceItem {
                space: Some(number.space),
                number: number.item,
            },
            ThreadNumber::Own(number) => SpaceItem {
                space: None,
                number,
            },
        })),
        Some(ItemWord::Review(Some(review))) => one(*review),
        Some(ItemWord::Review(None)) => {
            let space = ui::maybe_space_of(ctx, items.space.clone()).await?;
            one(review::show::latest_selector(ctx, space).await?)
        }
        Some(ItemWord::Current(current)) => Ok(vec![Path {
            entities: Entities::Current(*current),
            member: None,
        }]),
        Some(ItemWord::Paths(paths)) => Ok(paths.clone()),
        Some(ItemWord::Labels(_)) => bail!("view labels does not take {flag}"),
        Some(ItemWord::Watches) => bail!("view watches does not take {flag}"),
    }
}

async fn linked(ctx: &Context, items: &ItemArgs, kinds: &[LinkKind]) -> Result<Vec<Path>> {
    let given = ui::maybe_space_of(ctx, items.space.clone()).await?;
    let reading = ui::Acting::request(|space| {
        crate::client::connection::Prepared::<shoal_protocol::model::Located>::new(
            shoal_protocol::protocol::SpaceMethod::LocateSpace { space },
        )
    });
    let space = ui::select_space(ctx, given, Fallback::Picker(&reading)).await?;
    let space = Selector::Space(
        crate::client::spaces::locate(&ctx.paths, space)
            .await?
            .number(),
    );
    let sets = kinds
        .iter()
        .filter_map(|kind| Set::step(space, kind.selector_kind()));
    Ok(sets.map(|set| whole(Query::Set(set))).collect())
}

fn whole(query: Query) -> Path {
    Path {
        entities: Entities::Query(query),
        member: None,
    }
}
