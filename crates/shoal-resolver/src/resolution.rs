use anyhow::{Context as _, Result, bail};
use shoal_daemon_base::callers::Caller;
use shoal_forge_types::items::link::LinkKind;
use shoal_ids::member_ids::MemberNumber;
use shoal_ids::repository_ids::RepositoryNumber;
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_protocol::entities::{Entity, Resolved};
use shoal_protocol::item_numbers::{ItemKind, ItemNumber};
use shoal_protocol::refusal::{Reason, Refusal};
use shoal_selectors::{
    Conversation, PostItem, Reader, RepositoryItem, ReviewItem, Reviewed, Selector, SpaceItem,
};

use crate::daemon::{Daemon, FoundSpace, Numbered, Reported};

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
        Selector::ThisMachine => this_machine(daemon).await?,
        Selector::Repository(number) => (repository(daemon, number).await?, selector),
        Selector::Alert(number) => (alert(daemon, caller, number).await?, selector),
        Selector::Issue(item) => forge_item(daemon, reader, space, LinkKind::Issue, item).await?,
        Selector::Pr(item) => forge_item(daemon, reader, space, LinkKind::Pr, item).await?,
        Selector::Ci(item) => forge_item(daemon, reader, space, LinkKind::Ci, item).await?,
        Selector::Thread(item) => numbered(daemon, caller, reader, ItemKind::Thread, item).await?,
        Selector::Approval(item) => {
            numbered(daemon, caller, reader, ItemKind::Approval, item).await?
        }
        Selector::Post(item) => post(daemon, caller, context, item).await?,
        Selector::Review(item) => review(daemon, caller, context, item).await?,
    })
}

/// The post `item` names: its thread's post, which must exist where this
/// machine reads the thread, or an issue's or PR's, which its forge holds.
async fn post(
    daemon: &dyn Daemon,
    caller: &Caller,
    context: &Context,
    item: PostItem,
) -> Result<(Entity, Selector)> {
    let named = item.conversation.selector();
    let (conversation, whole) = Box::pin(one(daemon, caller, context, named)).await?;
    let whole = Selector::Post(PostItem {
        conversation: Conversation::of(whole).context("a post follows its conversation")?,
        ..item
    });
    let entity = match conversation {
        Entity::Thread { number } => {
            ensure_posted(daemon, caller, number, item.number, whole).await?;
            Entity::ThreadPost {
                thread: number,
                number: item.number,
            }
        }
        Entity::Item { url } => Entity::ItemPost {
            url,
            number: item.number,
        },
        _ => bail!("{whole} follows no conversation"),
    };
    Ok((entity, whole))
}

/// Refuse the post `number` of the thread `thread` where this machine
/// reads the thread and it holds no such post.
async fn ensure_posted(
    daemon: &dyn Daemon,
    caller: &Caller,
    thread: ItemNumber,
    number: u32,
    whole: Selector,
) -> Result<()> {
    let items = daemon.numbered_items();
    if items.readable_kind(caller, thread).await?.is_none() {
        return Ok(());
    }
    let thread = items.thread(caller, thread).await?;
    match thread.posts.iter().any(|post| post.number == number) {
        true => Ok(()),
        false => Err(absent(whole)),
    }
}

/// The review `item` names: a workspace's, by its number there, or a
/// PR's, which its forge holds.
async fn review(
    daemon: &dyn Daemon,
    caller: &Caller,
    context: &Context,
    item: ReviewItem,
) -> Result<(Entity, Selector)> {
    let named = match item.reviewed {
        Reviewed::Space(space) => Selector::Space(
            space
                .or(context.reader.space)
                .ok_or_else(|| ownerless(Selector::Review(item), &context.reader))?,
        ),
        Reviewed::Pr(pr) => Selector::Pr(pr),
    };
    let (reviewed, whole) = Box::pin(one(daemon, caller, context, named)).await?;
    let whole = Selector::Review(ReviewItem {
        reviewed: Reviewed::of(whole).context("a review follows what it reviews")?,
        ..item
    });
    let entity = match reviewed {
        Entity::Space { id, .. } => {
            match daemon.reviews().numbered(caller, &id, item.number).await? {
                Numbered::Absent => return Err(absent(whole)),
                Numbered::Here(_) | Numbered::Elsewhere => Entity::Review {
                    workspace: id,
                    number: item.number,
                },
            }
        }
        Entity::Item { url } => Entity::PrReview {
            url,
            number: item.number,
        },
        _ => bail!("{whole} follows nothing reviewed"),
    };
    Ok((entity, whole))
}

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

async fn space_numbered(
    daemon: &dyn Daemon,
    caller: &Caller,
    number: SpaceNumber,
) -> Result<Entity> {
    let selector = Selector::Space(number);
    let found = daemon.spaces().numbered(number).await?;
    let found = match found {
        Some(found) => found,
        None => {
            let unreachable = daemon.spaces().readable(caller).await?.unreachable;
            return Err(unfound(selector, unreachable));
        }
    };
    let message = format!("{selector} is not a space you read");
    daemon
        .reach()
        .ensure_reads(caller, &found.id, message)
        .await?;
    let (id, name) = (found.id, found.name);
    Ok(Entity::Space { id, name })
}

/// This machine, by its number where its network numbers it.
pub(crate) async fn this_machine(daemon: &dyn Daemon) -> Result<(Entity, Selector)> {
    let id = daemon.machines().here().await?;
    let machines = daemon.machines().machines().await?;
    let found = (machines.into_iter()).find(|machine| machine.id == id);
    let found = found.ok_or_else(|| {
        let message = "this machine knows no machine of its network while the hub cannot be asked";
        anyhow::Error::from(Refusal::new(Reason::NotFound, message))
    })?;
    let selector = found.selector();
    let (id, name) = (found.id, found.name);
    Ok((Entity::Machine { id, name }, selector))
}

async fn machine(daemon: &dyn Daemon, number: MemberNumber) -> Result<Entity> {
    let found = daemon.machines().numbered(number).await?;
    let found = found.ok_or_else(|| absent(Selector::Machine(number)))?;
    let (id, name) = (found.id, found.name);
    Ok(Entity::Machine { id, name })
}

async fn repository(daemon: &dyn Daemon, number: RepositoryNumber) -> Result<Entity> {
    let found = match daemon.repositories().numbered(number).await? {
        Some(found) => found,
        None => {
            let registered = daemon.repositories().registered().await?;
            (registered.members.into_iter())
                .map(|registered| registered.repository)
                .find(|repository| repository.number == number)
                .ok_or_else(|| unfound(Selector::Repository(number), registered.unreachable))?
        }
    };
    let (id, name) = (found.id, found.name);
    Ok(Entity::Repository { id, name })
}

async fn alert(daemon: &dyn Daemon, caller: &Caller, number: u64) -> Result<Entity> {
    match daemon.alerts().holds(caller, number).await? {
        true => Ok(Entity::Alert { number }),
        false => Err(absent(Selector::Alert(number))),
    }
}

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

async fn remote_item(
    daemon: &dyn Daemon,
    kind: LinkKind,
    number: RepositoryNumber,
    item: RepositoryItem,
) -> Result<(Entity, Selector)> {
    let registered = daemon.repositories().registered().await?;
    let found = (registered.members.into_iter())
        .find(|found| found.repository.number == number)
        .ok_or_else(|| unfound(Selector::Repository(number), registered.unreachable))?;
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
        None => {
            let spaces = daemon.spaces().readable(caller).await?;
            let listed = spaces.members.iter().any(|found| found.number == space);
            let unreachable = spaces.unreachable.filter(|_| !listed);
            return Err(unfound(whole, unreachable));
        }
    }
    let entity = match kind {
        ItemKind::Thread => Entity::Thread { number },
        ItemKind::Approval => Entity::Approval { number },
    };
    Ok((entity, whole))
}

/// The canonical number of the thread `number` names, which every space's
/// number for that thread shares; `number` itself for a thread neither this
/// machine nor a report of another knows.
pub(crate) async fn canonical_thread(
    daemon: &dyn Daemon,
    caller: &Caller,
    number: ItemNumber,
) -> Result<ItemNumber> {
    let items = daemon.numbered_items();
    let thread = match items.readable_kind(caller, number).await? {
        Some(_) => Some(items.thread(caller, number).await?),
        None => (reported(daemon, caller, number.space).await?)
            .and_then(|reported| reported.threads.into_iter().find(|t| t.number == number)),
    };
    Ok(thread.map_or(number, |thread| thread.canonical()))
}

async fn reported_kind(
    daemon: &dyn Daemon,
    caller: &Caller,
    number: ItemNumber,
) -> Result<Option<ItemKind>> {
    let Some(reported) = reported(daemon, caller, number.space).await? else {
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

/// This machine's coordination knows only its own spaces' threads, so
/// another machine's come as that machine reported them to the hub.
async fn reported(
    daemon: &dyn Daemon,
    caller: &Caller,
    space: SpaceNumber,
) -> Result<Option<Reported>> {
    let spaces = daemon.spaces().readable(caller).await?.members;
    let found = spaces.into_iter().find(|found| found.number == space);
    Ok(found.and_then(|found| found.reported))
}

pub(crate) fn absent(selector: Selector) -> anyhow::Error {
    let kind = selector.kind();
    Refusal::new(Reason::NotFound, format!("no {kind} {selector}")).into()
}

/// Why nothing this machine lists is `selector`: while the hub is
/// `unreachable`, another machine may still hold it.
fn unfound(selector: Selector, unreachable: Option<String>) -> anyhow::Error {
    let Some(why) = unreachable else {
        return absent(selector);
    };
    let message = format!(
        "no {} {selector} on this machine, and the hub cannot be asked about the others: {why}",
        selector.kind()
    );
    Refusal::new(Reason::MachineUnreachable, message).into()
}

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
