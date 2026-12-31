use shoal_client::{connection::Daemon, repositories, spaces};
use shoal_core::{
    item_targets::{self, Caller, ItemPlace},
    repository::{self, Origins},
};
use shoal_protocol::{
    entities::Entity,
    forge::items::reference::ItemInput,
    model::Repository,
    protocol::{ItemContext, RepoTarget},
    reach::Question,
    space_names::SpaceSelector,
};
use shoal_selectors::Current;

use super::{invalid, optional_space, resolved};
use crate::session::Context;

/// Where a request about issues, PRs or CI runs acts, as the CLI decides it
/// through [`item_targets`]: `space` names the space it acts from, and
/// `repository` the repository it acts on, a registered one by its
/// selector, such as `r3`, or any by OWNER/NAME or a URL. Without either,
/// it acts where the client runs or, by the URL `item`, in that item's
/// registered checkout.
pub(crate) async fn repo_target<D: Daemon>(
    context: &Context<D>,
    space: Option<SpaceSelector>,
    repository: Option<String>,
    item: Option<&ItemInput>,
) -> anyhow::Result<RepoTarget> {
    let space = optional_space(context, space).await?;
    let origins = shoal_git::origins();
    let registered = match &repository {
        Some(named) => registered(context, named, &origins).await?,
        None => None,
    };
    let acting = match (space, &registered) {
        (Some(space), _) => Some(ItemContext::space(space)),
        (None, Some((checkout, _))) => {
            let caller = caller(context).await?;
            caller.registered_context(checkout.id.clone())
        }
        (None, None) => unnamed_place(context, item, &origins).await?,
    };
    Ok(RepoTarget {
        context: acting,
        repository: registered.map(|(_, origin)| origin).or(repository),
    })
}

/// Where a request acts that names neither a space nor a registered
/// repository, as [`Caller::item_place`] decides.
async fn unnamed_place<D: Daemon>(
    context: &Context<D>,
    item: Option<&ItemInput>,
    origins: &Origins,
) -> anyhow::Result<Option<ItemContext>> {
    Ok(match caller(context).await?.item_place() {
        ItemPlace::Known(acting) => Some(acting),
        ItemPlace::ItemCheckout { otherwise } => match item {
            Some(ItemInput::Url(item)) => {
                let repos = repositories::list(&context.daemon).await?;
                item_targets::item_checkout(&repos, item, origins)
                    .await?
                    .or(otherwise)
            }
            _ => otherwise,
        },
    })
}

/// Who the client is, and where it acts without naming a space.
async fn caller<D: Daemon>(context: &Context<D>) -> anyhow::Result<Caller> {
    let current = match resolved(context, Current::Innermost).await?.entity {
        Entity::Space { id, .. } => Some(ItemContext::space(SpaceSelector::Id(id))),
        Entity::Repository { id, .. } => Some(ItemContext::Checkout(id)),
        _ => None,
    };
    if let Some(ItemContext::Space { space, .. }) = &current
        && outside_repositories(context, space).await?
    {
        let chat = space.clone();
        return Ok(Caller::ChatOutsideRepositories { chat });
    }
    Ok(match context.in_own_space() {
        true => Caller::Scoped { current },
        false => Caller::User { current },
    })
}

/// Whether `space` is a space without a repository, which acts in the
/// checkout of every registered repository as its own.
async fn outside_repositories<D: Daemon>(
    context: &Context<D>,
    space: &SpaceSelector,
) -> anyhow::Result<bool> {
    let space = spaces::present_space(&context.daemon, space, Question::Read).await?;
    Ok(space.is_some_and(|space| space.worktree().is_none() && space.repository_id().is_none()))
}

/// The registered repository `named` names, as [`repository_selector`]
/// takes it, with its origin.
async fn registered<D: Daemon>(
    context: &Context<D>,
    named: &str,
    origins: &Origins,
) -> anyhow::Result<Option<(Repository, String)>> {
    let selector = repository_selector(context, named).await?;
    let repos = repositories::list(&context.daemon).await?;
    item_targets::registered_origin(&repos, named, selector, origins).await
}

/// The registered repository `named` names: by its selector, such as `r3`,
/// a current one, such as `r.`, its name or its path in the client's
/// working directory.
pub(crate) async fn repository_selector<D: Daemon>(
    context: &Context<D>,
    named: &str,
) -> anyhow::Result<repository::Selector> {
    let Some(current) = Current::parse(named) else {
        return repository::named_in(named.to_owned(), context.directory());
    };
    let current = current.map_err(|refusal| invalid(refusal.to_string()))?;
    let resolved = resolved(context, current).await?;
    let Entity::Repository { id, .. } = resolved.entity else {
        let entity = resolved.selector;
        let message = format!("`{named}` names {entity}, where a repository belongs");
        return Err(invalid(message));
    };
    Ok(repository::Selector::Id(id))
}

/// Where a request reads the PR `item` of the registered repository
/// `repository` names, else of the one its URL names: from the caller's own
/// space where that space works in the repository, else from the
/// repository's checkout, as the CLI decides. A PR the client names by its
/// number alone is read where the client runs. A PR of no registered
/// repository fails with `invalid_target`.
pub(crate) async fn pr_place<D: Daemon>(
    context: &Context<D>,
    repository: Option<String>,
    item: &ItemInput,
) -> anyhow::Result<ItemContext> {
    let origins = shoal_git::origins();
    let checkout = match (repository, item) {
        (Some(named), _) => registered_checkout(context, &named, &origins).await?,
        (None, ItemInput::Url(url)) => {
            let repos = repositories::list(&context.daemon).await?;
            match repository::registered_for_item(&repos, url, &origins).await? {
                Some(checkout) => checkout.clone(),
                None => return Err(unregistered(&url.to_string())),
            }
        }
        (None, ItemInput::Number(_)) => {
            let place = unnamed_place(context, Some(item), &origins).await?;
            return place.ok_or_else(|| {
                invalid("the client runs in no repository; name the PR's repository".to_owned())
            });
        }
    };
    let own = match super::here(context).await? {
        Some(space) => spaces::present_space(&context.daemon, &space, Question::Control).await?,
        None => None,
    };
    Ok(match own {
        Some(own) if own.repository_id() == Some(&checkout.id) => {
            ItemContext::space(SpaceSelector::id(&own.id))
        }
        _ => ItemContext::Checkout(checkout.id),
    })
}

/// Where a request about a repository's config acts: in the space `space`,
/// or in the checkout of the registered repository `repository` names,
/// else in the space or the repository the client runs in, as the CLI
/// decides. Outside them all, it acts in no repository.
pub(crate) async fn repository_place<D: Daemon>(
    context: &Context<D>,
    space: Option<SpaceSelector>,
    repository: Option<String>,
) -> anyhow::Result<Option<ItemContext>> {
    let origins = shoal_git::origins();
    match (optional_space(context, space).await?, repository) {
        (Some(_), Some(_)) => Err(invalid(
            "name the space or the repository to act in, not both".to_owned(),
        )),
        (Some(space), None) => Ok(Some(ItemContext::space(space))),
        (None, Some(named)) => {
            let checkout = registered_checkout(context, &named, &origins).await?;
            Ok(Some(ItemContext::Checkout(checkout.id)))
        }
        (None, None) => Ok(match super::here(context).await? {
            Some(space) => Some(ItemContext::space(space)),
            None => super::checkout_here(context).await?,
        }),
    }
}

async fn registered_checkout<D: Daemon>(
    context: &Context<D>,
    named: &str,
    origins: &Origins,
) -> anyhow::Result<Repository> {
    match registered(context, named, origins).await? {
        Some((checkout, _)) => Ok(checkout),
        None => Err(unregistered(named)),
    }
}

fn unregistered(named: &str) -> anyhow::Error {
    invalid(format!(
        "{named} is in no registered repository; register it with `shoal repo add`"
    ))
}
