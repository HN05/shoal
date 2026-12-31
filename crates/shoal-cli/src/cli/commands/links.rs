use crate::cli::args::items::{LinkArgs, ReadyArgs, UnlinkArgs, WatchArgs};
use crate::cli::{
    context::CommandContext,
    leaf::{Effect, LeafCommand},
};
use crate::client::output::items::Linked;
use anyhow::{Result, bail, ensure};

use super::{claims, spaces};
use crate::client::assignments;
use crate::client::output::items::Registered;
use crate::{
    cli::{
        args::items::{ItemArgs, ItemWord, NamedItem, RelationArgs},
        client,
        context::Context,
        ui::{self, Acting},
    },
    forge::items::{
        link::{ItemKind, LinkKind, Selection},
        list::Search,
        reference::ItemInput,
    },
    model::{ReadyMarks, Relation, ReviewMark},
    protocol::{ItemContext, RepoTarget},
};
use shoal_protocol::{links::issue::Claim, space_names::SpaceSelector};

pub(super) async fn selection(ctx: &Context, items: &ItemArgs) -> Result<Selection> {
    Ok(match &items.item {
        None => Selection::default(),
        Some(ItemWord::Kind(kind)) => Selection {
            kind: Some(*kind),
            input: None,
        },
        Some(ItemWord::Item(item)) => Selection {
            kind: Some(item.kind),
            input: Some(item_input(ctx, item).await?),
        },
        Some(ItemWord::Current(current)) => {
            let url = ui::current_item(ctx, *current).await?;
            Selection {
                kind: Some(url.kind()),
                input: Some(ItemInput::Url(url)),
            }
        }
        Some(ItemWord::Review(_)) => bail!("a review is not an issue, PR or CI run"),
        Some(ItemWord::Thread(_)) => bail!("a thread is not an issue, PR or CI run"),
        Some(ItemWord::Labels(_)) => bail!("labels do not name a forge item"),
        Some(ItemWord::Watches) => bail!("watches do not name a forge item"),
        Some(ItemWord::Paths(paths)) => {
            let named: Vec<String> = paths.iter().map(ToString::to_string).collect();
            bail!("{} is not an issue, PR or CI run", named.join(", "))
        }
    })
}

/// What names `item` in a request: its number in the repository the
/// command acts in, else the URL the daemon resolves its selector to.
pub(in crate::cli::commands) async fn item_input(
    ctx: &Context,
    item: &NamedItem,
) -> Result<ItemInput> {
    let (Some(_), Some(selector)) = (item.repository, item.selector()) else {
        return Ok(item.input.clone());
    };
    let url = crate::client::named_items::selected(&ctx.paths, selector, None).await?;
    Ok(ItemInput::Url(url))
}

pub(super) async fn select(
    ctx: &Context,
    items: ItemArgs,
    acting: &Acting,
) -> Result<(SpaceSelector, Selection)> {
    let selection = selection(ctx, &items).await?;
    let space = ui::select_space(
        ctx,
        ui::maybe_space_of(ctx, items.space).await?,
        ui::Fallback::Picker(acting),
    );
    let space = space.await?;
    let target = ItemContext::space(space.clone()).into();
    let selection = resolve_kind(ctx, target, selection).await?;
    Ok((space, selection))
}

/// A bare number keeps no kind, which the daemon gives it as it reads.
pub(super) async fn in_context(
    ctx: &Context,
    items: ItemArgs,
    repo: Option<String>,
) -> Result<(RepoTarget, Selection)> {
    let selection = selection(ctx, &items).await?;
    let input = selection.input.as_ref();
    let reading =
        super::items::in_context(|target| crate::client::forge_reads::number_kind(target, 1));
    let target = super::items::select_item_target(
        ctx,
        ui::maybe_space_of(ctx, items.space).await?,
        repo,
        input,
        &reading,
    )
    .await?;
    Ok((target, selection))
}

pub(super) async fn select_in_context(
    ctx: &Context,
    items: ItemArgs,
    repo: Option<String>,
) -> Result<(RepoTarget, Selection)> {
    let (target, selection) = in_context(ctx, items, repo).await?;
    let selection = match in_own_space(&target) {
        true => resolve_kind(ctx, target.clone(), selection).await?,
        false => selection,
    };
    Ok((target, selection))
}

/// Whether `target` is the own repository of the space it comes from, whose
/// linked items a number may name.
pub(super) fn in_own_space(target: &RepoTarget) -> bool {
    let own = matches!(
        &target.context,
        Some(ItemContext::Space {
            repository: None,
            ..
        })
    );
    own && target.repository.is_none()
}

/// Give a number selected without a kind the kind of the item with that
/// number in the `target` repository: in a space's own, that of the linked
/// one, otherwise the kind the forge reports for it.
async fn resolve_kind(
    ctx: &Context,
    target: RepoTarget,
    selection: Selection,
) -> Result<Selection> {
    let (None, Some(ItemInput::Number(number))) = (selection.kind, &selection.input) else {
        return Ok(selection);
    };
    let kind = client::number_kind(target, *number)
        .send(&ctx.paths)
        .await?;
    Ok(Selection {
        kind: Some(kind),
        ..selection
    })
}

impl LeafCommand for LinkArgs {
    const PATH: &'static [&'static str] = &["link"];
    const EFFECT: Effect = Effect::Action;
    type Output = Linked;
}

impl LeafCommand for UnlinkArgs {
    const PATH: &'static [&'static str] = &["unlink"];
    const EFFECT: Effect = Effect::Action;
    type Output = Linked;
}

impl LeafCommand for WatchArgs {
    const PATH: &'static [&'static str] = &["watch"];
    const EFFECT: Effect = Effect::Read;
    type Output = crate::client::output::items::Watched;
}

impl LeafCommand for ReadyArgs {
    const PATH: &'static [&'static str] = &["ready"];
    const EFFECT: Effect = Effect::Action;
    type Output = Vec<shoal_protocol::model::ReviewMark>;
}

/// An issue it assigns while other spaces work it asks first, unless `yes`.
pub(super) async fn link(
    ctx: &CommandContext<LinkArgs>,
    items: RelationArgs,
    yes: bool,
) -> Result<i32> {
    let (items, relation) = items.split()?;
    let selected = selection(ctx, &items).await?;
    ensure!(
        selected.input.is_some() || ctx.interactive(),
        "link needs an issue or PR number, or an issue, PR or CI run URL"
    );
    let linking = linking(relation);
    let space = ui::select_space(
        ctx,
        ui::maybe_space_of(ctx, items.space).await?,
        ui::Fallback::Picker(&linking),
    );
    let space = space.await?;
    let context = ItemContext::space(space.clone());
    let selected = resolve_kind(ctx, context.clone().into(), selected).await?;
    let (kind, input) = match selected {
        Selection {
            kind: Some(kind),
            input: Some(input),
        } => (kind, input),
        Selection { kind, .. } => pick_open_item(ctx, context.clone(), kind).await?,
    };
    let linked = claims::claimed(ctx, Claim::confirmed(yes), async |claim| {
        let link = crate::client::items::link;
        (link(space.clone(), (relation, kind), input.clone(), None, claim))
            .send(&ctx.paths)
            .await
    })
    .await?;
    if let Some(error) = linked.title_error {
        eprintln!("Title unavailable: {error}");
    }
    print_warnings(&linked.warnings);
    ctx.emit(
        &link_outcome(kind, relation),
        Registered {
            registered: true,
            relation: Some(relation),
            warnings: linked.warnings,
        },
    )?;
    Ok(0)
}

fn link_outcome(kind: LinkKind, relation: Relation) -> String {
    match (relation, kind) {
        (_, LinkKind::Ci) => {
            format!("CI run linked as {relation}; shoal watch reports when it finishes.")
        }
        (Relation::Assigned, LinkKind::Pr) => {
            "PR linked as assigned; run shoal watch pr for updates and shoal done once no work is left.".into()
        }
        (Relation::Assigned, LinkKind::Issue) => {
            "Issue linked as assigned; closure can complete the assignment.".into()
        }
        (Relation::Opened, LinkKind::Pr) => "PR linked as opened.".into(),
        (Relation::Opened, LinkKind::Issue) => "Issue linked as opened.".into(),
        (Relation::Related, LinkKind::Pr) => "PR linked as related.".into(),
        (Relation::Related, LinkKind::Issue) => "Issue linked as related.".into(),
    }
}

/// Choose an open issue or PR of the space's repository, asking for the
/// kind when it is not given; runs have no list to choose from.
async fn pick_open_item(
    ctx: &Context,
    context: ItemContext,
    kind: Option<LinkKind>,
) -> Result<(LinkKind, ItemInput)> {
    let kind = match kind {
        Some(LinkKind::Ci) => bail!("link ci needs a run's number or URL"),
        kind => kind.and_then(LinkKind::item),
    };
    let kind = match kind {
        Some(kind) => kind,
        None => ui::pick_choice(
            ctx,
            "Link> ",
            &[(ItemKind::Issue, "Issue"), (ItemKind::Pr, "Pull request")],
        )?,
    };
    let items = client::list_items(&ctx.paths, context.into(), kind, Search::picker()).await?;
    let number = match kind {
        ItemKind::Issue => ui::pick_item(ctx, "Issue> ", "issues", items)?,
        ItemKind::Pr => ui::pick_item(ctx, "Pull request> ", "pull requests", items)?,
    };
    Ok((kind.into(), ItemInput::Number(number)))
}

pub(super) async fn unlink(ctx: &CommandContext<UnlinkArgs>, items: RelationArgs) -> Result<i32> {
    let (items, relation) = items.split()?;
    let (space, selected) = select(ctx, items, &unlinking(relation)).await?;
    let unlinked =
        crate::client::items::unlink(space.clone(), relation, selected.kind, selected.input);
    let unlinked = unlinked.send(&ctx.paths).await?;
    print_warnings(&unlinked.warnings);
    let unlinked = Registered {
        registered: false,
        relation: None,
        warnings: unlinked.warnings,
    };
    ctx.emit("Items unlinked", unlinked)?;
    Ok(0)
}

pub(super) fn print_warnings(warnings: &[String]) {
    for warning in warnings {
        eprintln!("warning: {warning}");
    }
}

/// Wait for the activity of the items selected in a space, an item of the
/// registered repository `repo` names for a space without a repository.
pub(super) async fn watch(
    ctx: &CommandContext<WatchArgs>,
    items: ItemArgs,
    repo: Option<String>,
    timeout: Option<u64>,
    resumed: bool,
) -> Result<i32> {
    let selection = selection(ctx, &items).await?;
    // An unknown repository is refused before a picker asks for the space.
    let repository = match repo {
        Some(repo) => Some(super::items::named_repository(ctx, &repo).await?.id),
        None => None,
    };
    let watching = watching();
    let space = ui::select_space(
        ctx,
        ui::maybe_space_of(ctx, items.space).await?,
        ui::Fallback::Picker(&watching),
    );
    let space = space.await?;
    let context = ItemContext::Space {
        space: space.clone(),
        repository: repository.clone(),
    };
    let selection = resolve_kind(ctx, context.into(), selection).await?;
    spaces::watch_items(ctx, space, selection, repository, timeout, resumed).await
}

pub(super) async fn ready(ctx: &CommandContext<ReadyArgs>, items: ItemArgs) -> Result<i32> {
    let (space, selection) = select(ctx, items, &marking()).await?;
    let outcomes = (assignments::mark_ready(space.clone(), selection))
        .send(&ctx.paths)
        .await?;
    let ReadyMarks { marks, skipped } = outcomes.into();
    for skipped in &skipped {
        eprintln!("Skipped PR {}: {}", skipped.url, skipped.reason);
    }
    for warning in marks.iter().flat_map(|mark| &mark.warnings) {
        eprintln!("{warning}");
    }
    ctx.emit(
        &format!("Ready for review:\n{}", review_lines(&marks)),
        marks,
    )?;
    Ok(0)
}

/// `draft` overrides `[pr] draft_on_unready` when given.
pub(super) async fn unready(
    ctx: &CommandContext<ReadyArgs>,
    items: ItemArgs,
    draft: Option<bool>,
) -> Result<i32> {
    let (space, selection) = select(ctx, items, &clearing()).await?;
    let marks = (assignments::clear_ready(space.clone(), selection, draft))
        .send(&ctx.paths)
        .await?;
    let message = format!("Ready-for-review marks cleared:\n{}", review_lines(&marks));
    ctx.emit(&message, marks)?;
    Ok(0)
}

pub(super) fn review_lines(marks: &[ReviewMark]) -> String {
    marks
        .iter()
        .map(|mark| match (mark.kind, &mark.url) {
            (Some(kind), Some(url)) => format!("  {kind} {url}"),
            _ => "  space".to_owned(),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The item, which the space's context classifies once it is picked, decides
/// nothing of which spaces the link reaches.
pub(super) fn linking(relation: Relation) -> Acting {
    Acting::request(move |space| {
        let item = ItemInput::Number(1);
        let kind = (relation, LinkKind::Issue);
        crate::client::items::link(space, kind, item, None, Claim::Sole)
    })
}

pub(super) fn unlinking(relation: Relation) -> Acting {
    Acting::request(move |space| crate::client::items::unlink(space, relation, None, None))
}

/// The items decide nothing of which spaces a watch reaches.
pub(super) fn watching() -> Acting {
    Acting::request(|space| crate::client::items::watch(space, Selection::default(), None, None))
}

pub(super) fn marking() -> Acting {
    Acting::request(|space| assignments::mark_ready(space, Selection::default()))
}

pub(super) fn clearing() -> Acting {
    Acting::request(|space| assignments::clear_ready(space, Selection::default(), None))
}
