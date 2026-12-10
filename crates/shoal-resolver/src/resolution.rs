use anyhow::Result;
use shoal_daemon_base::callers::Caller;
use shoal_forge_types::items::link::LinkKind;
use shoal_ids::member_ids::MemberNumber;
use shoal_ids::repository_ids::RepositoryNumber;
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_protocol::entities::{Entity, Resolved};
use shoal_protocol::item_numbers::{ItemKind, ItemNumber};
use shoal_protocol::refusal::{Reason, Refusal};
use shoal_selectors::{Reader, RepositoryItem, Selector, SpaceItem};

use crate::daemon::{Daemon, FoundSpace};

/// The entity `selector` names for `caller`, which reads it, with its
/// selector as the caller reads it. An item without its owner takes the
/// owner from the space `context`: its repository, or its own threads and
/// approval requests.
pub async fn resolve(
    daemon: &dyn Daemon,
    caller: &Caller,
    context: Option<&SpaceId>,
    selector: Selector,
) -> Result<Resolved> {
    let context = Context::of(daemon, context).await?;
    let (entity, whole) = one(daemon, caller, &context, selector).await?;
    Ok(Resolved {
        selector: context.reader.read(whole),
        entity,
    })
}

/// The space a selector resolves in, with the owners it gives.
pub(crate) struct Context {
    pub space: Option<FoundSpace>,
    pub reader: Reader,
}

impl Context {
    pub(crate) async fn of(daemon: &dyn Daemon, id: Option<&SpaceId>) -> Result<Self> {
        let space = match id {
            Some(id) => daemon.spaces().space(id).await?,
            None => None,
        };
        let reader = reader(daemon, space.as_ref()).await?;
        Ok(Self { space, reader })
    }
}

/// The entity `selector` names for `caller` in `context`, with its whole
/// selector, its owner included.
pub(crate) async fn one(
    daemon: &dyn Daemon,
    caller: &Caller,
    context: &Context,
    selector: Selector,
) -> Result<(Entity, Selector)> {
    let reader = &context.reader;
    let space = context.space.as_ref();
    Ok(match selector {
        Selector::Space(number) => (space_numbered(daemon, caller, number).await?, selector),
        Selector::Machine(number) => (machine(daemon, number).await?, selector),
        Selector::Repository(number) => (repository(daemon, number).await?, selector),
        Selector::Alert(number) => (alert(daemon, caller, number).await?, selector),
        Selector::Issue(item) => forge_item(daemon, reader, space, LinkKind::Issue, item).await?,
        Selector::Pr(item) => forge_item(daemon, reader, space, LinkKind::Pr, item).await?,
        Selector::Ci(item) => forge_item(daemon, reader, space, LinkKind::Ci, item).await?,
        Selector::Thread(item) => numbered(daemon, caller, reader, ItemKind::Thread, item).await?,
        Selector::Approval(item) => {
            numbered(daemon, caller, reader, ItemKind::Approval, item).await?
        }
    })
}

/// Whoever resolves in `context`, with the owners it gives.
async fn reader(daemon: &dyn Daemon, context: Option<&FoundSpace>) -> Result<Reader> {
    let Some(context) = context else {
        return Ok(Reader::default());
    };
    let repository = match &context.repository {
        Some(id) => daemon.repositories().repository(id).await?,
        None => None,
    };
    Ok(Reader {
        repository: repository.map(|repository| repository.number),
        space: Some(context.number),
    })
}

/// The space numbered `number`, which `caller` reads.
async fn space_numbered(
    daemon: &dyn Daemon,
    caller: &Caller,
    number: SpaceNumber,
) -> Result<Entity> {
    let selector = Selector::Space(number);
    let found = daemon.spaces().numbered(number).await?;
    let found = found.ok_or_else(|| absent(selector))?;
    if !daemon.reach().reads(caller, &found.id).await? {
        let message = format!("{selector} is not a space you read");
        return Err(Refusal::new(Reason::NotFound, message).into());
    }
    let (id, name) = (found.id, found.name);
    Ok(Entity::Space { id, name })
}

async fn machine(daemon: &dyn Daemon, number: MemberNumber) -> Result<Entity> {
    let found = daemon.machines().numbered(number).await?;
    let found = found.ok_or_else(|| absent(Selector::Machine(number)))?;
    let (id, name) = (found.id, found.name);
    Ok(Entity::Machine { id, name })
}

/// The repository numbered `number`, registered here or on another
/// machine of the hub.
async fn repository(daemon: &dyn Daemon, number: RepositoryNumber) -> Result<Entity> {
    let found = match daemon.repositories().numbered(number).await? {
        Some(found) => Some(found),
        None => (daemon
            .repositories()
            .registered()
            .await?
            .members
            .into_iter())
        .map(|registered| registered.repository)
        .find(|repository| repository.number == number),
    };
    let found = found.ok_or_else(|| absent(Selector::Repository(number)))?;
    let (id, name) = (found.id, found.name);
    Ok(Entity::Repository { id, name })
}

/// The alert numbered `number`, which `caller` sent or received.
async fn alert(daemon: &dyn Daemon, caller: &Caller, number: u64) -> Result<Entity> {
    match daemon.alerts().holds(caller, number).await? {
        true => Ok(Entity::Alert { number }),
        false => Err(absent(Selector::Alert(number))),
    }
}

/// The issue, PR or CI run `item` names, in its own repository or else in
/// the one `reader` works in.
async fn forge_item(
    daemon: &dyn Daemon,
    reader: &Reader,
    context: Option<&FoundSpace>,
    kind: LinkKind,
    item: RepositoryItem,
) -> Result<(Entity, Selector)> {
    let named = kind.item_selector(item);
    let repository = match item.repository {
        Some(number) => match daemon.repositories().numbered(number).await? {
            Some(found) => found,
            None => return remote_item(daemon, kind, number, item).await,
        },
        None => {
            let id = context.and_then(|space| space.repository.clone());
            let found = match id {
                Some(id) => daemon.repositories().repository(&id).await?,
                None => None,
            };
            found.ok_or_else(|| ownerless(named, reader))?
        }
    };
    let url = (daemon.repositories())
        .item(&repository.id, kind, item.number)
        .await?;
    let whole = RepositoryItem {
        repository: Some(repository.number),
        ..item
    };
    Ok((Entity::Item { url }, kind.item_selector(whole)))
}

/// The issue, PR or CI run `item` of the repository numbered `number`,
/// which only another machine of the hub registers, named on the forge it
/// is cloned from.
async fn remote_item(
    daemon: &dyn Daemon,
    kind: LinkKind,
    number: RepositoryNumber,
    item: RepositoryItem,
) -> Result<(Entity, Selector)> {
    let registered = daemon.repositories().registered().await?.members;
    let found = (registered.into_iter()).find(|found| found.repository.number == number);
    let found = found.ok_or_else(|| absent(Selector::Repository(number)))?;
    let origin = found.origin.ok_or_else(|| {
        anyhow::anyhow!(
            "{} has no origin to name its items by",
            Selector::Repository(number)
        )
    })?;
    let url = (daemon.repositories())
        .item_at(&origin, kind, item.number)
        .await?;
    Ok((Entity::Item { url }, kind.item_selector(item)))
}

/// The thread or approval request `item` names, in its own space or else
/// the one `reader` works in, which `caller` reads.
async fn numbered(
    daemon: &dyn Daemon,
    caller: &Caller,
    reader: &Reader,
    kind: ItemKind,
    item: SpaceItem,
) -> Result<(Entity, Selector)> {
    let named = kind.named(item.space, item.number);
    let space = item
        .space
        .or(reader.space)
        .ok_or_else(|| ownerless(named, reader))?;
    let number = ItemNumber {
        space,
        item: item.number,
    };
    let whole = kind.selector(number);
    let found = match daemon
        .numbered_items()
        .readable_kind(caller, number)
        .await?
    {
        Some(found) => Some(found),
        None => reported_kind(daemon, caller, number).await?,
    };
    match found {
        Some(found) if found == kind => {}
        Some(other) => {
            return Err(Refusal::new(Reason::NotFound, other.misdirected(number)).into());
        }
        None => return Err(absent(whole)),
    }
    let entity = match kind {
        ItemKind::Thread => Entity::Thread { number },
        ItemKind::Approval => Entity::Approval { number },
    };
    Ok((entity, whole))
}

/// Whether `number` is a thread or an approval request of a space on
/// another machine that the caller reads, as that machine reported it to
/// the hub; this machine's coordination knows only its own spaces'.
async fn reported_kind(
    daemon: &dyn Daemon,
    caller: &Caller,
    number: ItemNumber,
) -> Result<Option<ItemKind>> {
    let spaces = daemon.spaces().readable(caller).await?.members;
    let space = spaces.iter().find(|space| space.number == number.space);
    let Some(reported) = space.and_then(|space| space.reported.as_ref()) else {
        return Ok(None);
    };
    let thread = reported
        .threads
        .iter()
        .any(|thread| thread.number == number);
    let approval = (reported.approvals.iter()).any(|request| request.number == number);
    Ok(match (thread, approval) {
        (true, _) => Some(ItemKind::Thread),
        (false, true) => Some(ItemKind::Approval),
        (false, false) => None,
    })
}

/// The refusal of `selector`, which names nothing the caller reads.
pub(crate) fn absent(selector: Selector) -> anyhow::Error {
    let kind = selector.kind();
    Refusal::new(Reason::NotFound, format!("no {kind} {selector}")).into()
}

/// The refusal of `selector`, whose owner neither it nor the context gives.
pub(crate) fn ownerless(selector: Selector, reader: &Reader) -> anyhow::Error {
    let owner = selector
        .kind()
        .owner()
        .map_or("owner", |owner| owner.noun());
    let example = match reader.space {
        Some(_) => String::new(),
        None => " outside a space".to_owned(),
    };
    let message = format!(
        "{selector} names no {owner}{example}: name it before the item, as in {}1/{selector}",
        selector.kind().owner().map_or("", |owner| owner.prefix())
    );
    Refusal::new(Reason::NotFound, message).into()
}

#[cfg(test)]
mod tests;
