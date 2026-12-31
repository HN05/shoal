use crate::cli::args::space_arg::SpaceArg;
use anyhow::{Result, ensure};
use shoal_protocol::reach::Question;

use crate::{
    cli::{
        context::Context,
        ui::{self, Acting},
    },
    client::connection::Sendable,
    forge::{ForgeRepo, items::reference::ItemInput},
    item_targets::{self, Caller, ItemPlace},
    model::Repository,
    protocol::{ItemContext, RepoTarget},
    repository,
};
use shoal_protocol::space_names::SpaceSelector;

const NO_CONTEXT: &str =
    "no current space or registered checkout; run this in one, or pass --space or --repo";

const NO_REPOSITORY: &str =
    "no current workspace or registered checkout; run this in one, or pass --repo";

pub(in crate::cli::commands) async fn select_space_item_context(
    ctx: &Context,
    space: Option<SpaceSelector>,
    item: Option<&ItemInput>,
    acting: &Acting,
) -> Result<ItemContext> {
    match known_item_context(ctx, space, item).await? {
        Some(context) => Ok(context),
        None => picked_space(ctx, acting).await,
    }
}

/// The repository a command about an issue, PR or CI run acts in: the one
/// `repo` names, as [`select_repo_context`] finds it, else that of the
/// context [`known_item_context`] finds, else the one the URL `item` names
/// from nowhere, else that of a space the user picks.
pub(in crate::cli::commands) async fn select_item_target(
    ctx: &Context,
    space: Option<SpaceSelector>,
    repo: Option<String>,
    item: Option<&ItemInput>,
    acting: &Acting,
) -> Result<RepoTarget> {
    if repo.is_some() {
        return select_repo_context(ctx, repo).await;
    }
    let context = match known_item_context(ctx, space, item).await? {
        Some(context) => Some(context),
        None if matches!(item, Some(ItemInput::Url(_))) => None,
        None => Some(picked_space(ctx, acting).await?),
    };
    Ok(RepoTarget {
        context,
        repository: None,
    })
}

/// Where a command about the space's items runs without asking, as
/// [`Caller::item_place`] decides: in the space `space` names, else where
/// the caller runs, with the registered repository of the issue or PR URL
/// `item` before a space without a repository and after anywhere else.
async fn known_item_context(
    ctx: &Context,
    space: Option<SpaceSelector>,
    item: Option<&ItemInput>,
) -> Result<Option<ItemContext>> {
    if let Some(space) = space {
        let space = ui::select_space(ctx, Some(space), ui::Fallback::OwnSpace).await?;
        return Ok(Some(ItemContext::space(space)));
    }
    match caller(ctx).await?.item_place() {
        ItemPlace::Known(context) => Ok(Some(context)),
        ItemPlace::ItemCheckout { otherwise } => Ok(item_checkout(ctx, item).await?.or(otherwise)),
    }
}

async fn picked_space(ctx: &Context, acting: &Acting) -> Result<ItemContext> {
    ensure!(ctx.interactive(), "{NO_CONTEXT}");
    let space = ui::select_space(ctx, None, ui::Fallback::Picker(acting)).await?;
    Ok(ItemContext::space(space))
}

pub(in crate::cli::commands) fn in_context<R: Sendable>(
    request: impl Fn(RepoTarget) -> R + Send + Sync + 'static,
) -> Acting {
    Acting::request(move |space| {
        request(RepoTarget {
            context: Some(ItemContext::space(space)),
            repository: None,
        })
    })
}

/// The repository a command whose `--repo` names any repository acts in.
/// The user's command runs in a registered repository's checkout, without a
/// workspace; any other repository is reached from the current context,
/// else by its URL alone, else from a repository the user picks.
pub(in crate::cli::commands) async fn select_repo_context(
    ctx: &Context,
    repo: Option<String>,
) -> Result<RepoTarget> {
    if let Some(target) = registered_target(ctx, repo.as_deref()).await? {
        return Ok(target);
    }
    // Refuse a bad repository before the picker asks for anything.
    repo.as_deref().map(ForgeRepo::check_named).transpose()?;
    let context = match current_context(ctx).await? {
        Some(context) => Some(context),
        None if named_by_url(repo.as_deref()) => None,
        None => Some(picked_repository(ctx).await?),
    };
    Ok(RepoTarget {
        context,
        repository: repo,
    })
}

/// Whether `repo` names a repository by its URL, which reaches its forge
/// from anywhere.
fn named_by_url(repo: Option<&str>) -> bool {
    repo.is_some_and(ForgeRepo::named_by_url)
}

async fn picked_repository(ctx: &Context) -> Result<ItemContext> {
    ensure!(ctx.interactive(), "{NO_REPOSITORY}");
    let repos = crate::client::repositories::list(&ctx.paths).await?;
    let picked = ui::pick(ctx, "Repository> ", ui::repository_choices(repos).await)?;
    Ok(ItemContext::Checkout(picked.into()))
}

/// [`select_repo_context`] for `issue open`, which also takes the space to
/// open the issue from, a workspace or chat, and whose picker offers spaces,
/// since `--link` assigns the issue to one.
pub(in crate::cli::commands) async fn select_open_context(
    ctx: &Context,
    space: Option<SpaceArg>,
    repo: Option<String>,
    acting: &Acting,
) -> Result<RepoTarget> {
    // The space a command names opens the issue, so a registered repository
    // is only its origin there.
    let repo = match space {
        Some(_) => forge_repository(ctx, repo).await?,
        None => match registered_target(ctx, repo.as_deref()).await? {
            Some(target) => return Ok(target),
            None => repo,
        },
    };
    // Refuse a bad repository before the picker asks for anything.
    repo.as_deref().map(ForgeRepo::check_named).transpose()?;
    if space.is_none() && named_by_url(repo.as_deref()) && current_context(ctx).await?.is_none() {
        return Ok(RepoTarget {
            context: None,
            repository: repo,
        });
    }
    let space = ui::maybe_space_of(ctx, space).await?;
    let context = select_space_item_context(ctx, space, None, acting).await?;
    Ok(RepoTarget {
        context: Some(context),
        repository: repo,
    })
}

async fn item_checkout(ctx: &Context, item: Option<&ItemInput>) -> Result<Option<ItemContext>> {
    let Some(ItemInput::Url(item)) = item else {
        return Ok(None);
    };
    let repos = crate::client::repositories::list(&ctx.paths).await?;
    item_targets::item_checkout(&repos, item, &crate::cli::checkouts::origins()).await
}

/// Who runs this command, and where it acts without naming a space.
async fn caller(ctx: &Context) -> Result<Caller> {
    if let Some(chat) = chat_outside_repositories(ctx).await? {
        return Ok(Caller::ChatOutsideRepositories { chat });
    }
    let current = current_context(ctx).await?;
    Ok(match ctx.inherits_scope() {
        true => Caller::Scoped { current },
        false => Caller::User { current },
    })
}

/// The chat this runs in, when it has no repository and so acts in the
/// checkout of every registered repository as its own.
async fn chat_outside_repositories(ctx: &Context) -> Result<Option<SpaceSelector>> {
    let Some(chat) = ui::current_without_worktree(ctx, &None) else {
        return Ok(None);
    };
    let chat = SpaceSelector::id(&chat);
    let space = crate::client::spaces::present_space(&ctx.paths, &chat, Question::Control).await?;
    let outside =
        space.is_some_and(|space| space.worktree().is_none() && space.repository_id().is_none());
    Ok(outside.then_some(chat))
}

/// The registered repository `repo` names, by its number, name or path,
/// which the target names by its `origin`, so an item's, run's or
/// workflow's URL of another one is refused rather than followed, acting
/// where [`Caller::registered_context`] decides.
async fn registered_target(ctx: &Context, repo: Option<&str>) -> Result<Option<RepoTarget>> {
    let Some(named) = repo else {
        return Ok(None);
    };
    let Some((checkout, origin)) = registered_origin(ctx, named).await? else {
        return Ok(None);
    };
    Ok(Some(RepoTarget {
        repository: Some(origin),
        context: caller(ctx).await?.registered_context(checkout.id),
    }))
}

/// `repo`, with the origin of the registered repository it names in its
/// place, since only the origin names that repository to its forge.
async fn forge_repository(ctx: &Context, repo: Option<String>) -> Result<Option<String>> {
    let Some(named) = repo else {
        return Ok(None);
    };
    let origin = registered_origin(ctx, &named).await?;
    Ok(Some(origin.map_or(named, |(_, origin)| origin)))
}

async fn registered_origin(ctx: &Context, named: &str) -> Result<Option<(Repository, String)>> {
    let selector = ui::named_repository(ctx, named.to_owned()).await?;
    let repos = crate::client::repositories::list(&ctx.paths).await?;
    let origins = crate::cli::checkouts::origins();
    item_targets::registered_origin(&repos, named, selector, &origins).await
}

/// The chat this runs in, else a scoped caller's own workspace, else the
/// repository of the registered checkout or worktree the user's terminal
/// runs in, which names no space.
pub(in crate::cli::commands) async fn current_context(
    ctx: &Context,
) -> Result<Option<ItemContext>> {
    if let Some(chat) = ui::current_without_worktree(ctx, &None) {
        return Ok(Some(ItemContext::space(SpaceSelector::id(&chat))));
    }
    match ui::select_workspace(ctx, None, ui::Fallback::OwnSpace).await {
        Ok(workspace) => {
            return Ok(Some(ItemContext::space(workspace)));
        }
        Err(error) if error.is::<ui::NoCurrentWorkspace>() => {}
        Err(error) => return Err(error),
    }
    let repos = crate::client::repositories::list(&ctx.paths).await?;
    let repository = super::super::issues::current_repository_id(ctx, &repos).await?;
    Ok(repository.map(ItemContext::Checkout))
}

pub(in crate::cli::commands) async fn named_repository(
    ctx: &Context,
    repo: &str,
) -> Result<Repository> {
    let selector = ui::named_repository(ctx, repo.to_owned()).await?;
    let repos = crate::client::repositories::list(&ctx.paths).await?;
    Ok(
        repository::select(&repos, selector, &crate::cli::checkouts::origins())
            .await?
            .clone(),
    )
}
