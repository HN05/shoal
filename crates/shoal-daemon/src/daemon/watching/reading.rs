//! One read of everything a space watches, as that space may read it.
use std::collections::HashMap;
use std::sync::Arc;

use anyhow::{Context as _, Result, bail};
use futures_util::{StreamExt as _, stream};
use shoal_daemon_base::alerts;
use shoal_daemon_base::callers::Caller;
use shoal_daemon_base::events;
use shoal_forge::updates::Snapshot;
use shoal_forge_types::items::link::Selection;
use shoal_forge_types::items::reference::ItemRef;
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_links::wait::reads::Lookup;
use shoal_protocol::alerts::{Alert, AlertKind};
use shoal_protocol::entities::{Entity, Page};
use shoal_protocol::events::EventCursor;
use shoal_protocol::following::{Pace, Shown};
use shoal_protocol::item_numbers::ItemNumber;
use shoal_protocol::refusal::Reason;
use shoal_protocol::sections::Content;
use shoal_protocol::view_rows::{Layout, ViewRow};
use shoal_resolver::Viewing;
use shoal_resolver::daemon as resolver;
use shoal_selectors::{Member as Named, Path, Root, Section, Selector, SpaceItem};
use shoal_watches::daemon::{Reads, Wanted};
use shoal_watches::facts::Facts;
use shoal_watches::identity::Identity;
use shoal_watches::logs::Follow;
use shoal_watches::observe::{Access, Activity, Events, Found, Kept, Missing, Reading};
use shoal_watches::{Member, Position, turns};

use super::super::requests::overviews;
use super::Manager;

/// Events that one read takes of a space's log. The next read goes on where
/// it stopped.
const EVENTS: u32 = 500;
/// Entries that one read takes of the log of a space another machine runs.
const EVENTS_ELSEWHERE: u32 = 200;
/// Items whose activity is read from a forge at once.
const ITEMS_AT_ONCE: usize = 4;
const POST_BYTES: usize = 300;

pub(super) async fn read(
    manager: &Arc<Manager>,
    owner: &SpaceId,
    wanted: Vec<Wanted>,
    untold: Vec<Identity>,
) -> Reads {
    let mut reader = Reader::new(manager, owner).await;
    let mut rows = Vec::new();
    for wanted in &wanted {
        rows.push(reader.rows(&wanted.path).await);
    }
    let pace = {
        let paths: Vec<Path> = wanted.iter().map(|wanted| wanted.path.clone()).collect();
        let read = rows.iter().filter_map(|rows| rows.as_ref().ok());
        Pace::of(&paths, read.flat_map(|rows| rows.rows.iter()).map(shown))
    };
    let items = reader.watched_items(&wanted, &rows);
    reader.read_items(items).await;
    let mut watches = Vec::new();
    for (wanted, rows) in wanted.into_iter().zip(rows) {
        watches.push(match rows {
            Ok(rows) => reader.reading(wanted, rows).await,
            Err(error) => Err(error),
        });
    }
    let access = reader.access_to_all(&watches, untold).await;
    Reads {
        watches,
        access,
        pace,
    }
}

fn shown(row: &ViewRow) -> Shown<'_> {
    Shown {
        entity: &row.entity,
        line: row.line.as_ref(),
        state: row.line.is_some(),
    }
}

/// Everything a path reaches.
#[derive(Default)]
struct Rows {
    rows: Vec<ViewRow>,
    partial: Vec<String>,
}

/// Reads each entity once, so that overlapping watches see the same.
struct Reader<'a> {
    manager: &'a Arc<Manager>,
    owner: &'a SpaceId,
    caller: Caller,
    /// The newest event here before anything was read, from which the
    /// history of what the watches newly found starts; none where it could
    /// not be read.
    started: Option<i64>,
    /// The places of the alerts the watches found.
    alerts: HashMap<u64, i64>,
    /// Whether watches start turns of the agent of each space.
    woken: HashMap<SpaceId, bool>,
    items: HashMap<ItemRef, Option<Box<Snapshot>>>,
    access: HashMap<String, Access>,
    owners: HashMap<SpaceNumber, SpaceId>,
}

impl<'a> Reader<'a> {
    async fn new(manager: &'a Arc<Manager>, owner: &'a SpaceId) -> Self {
        Self {
            manager,
            owner,
            caller: super::reader(owner),
            started: (events::latest(&manager.store).await.ok()).map(EventCursor::id),
            alerts: HashMap::new(),
            woken: HashMap::new(),
            items: HashMap::new(),
            access: HashMap::new(),
            owners: HashMap::new(),
        }
    }

    /// What a watch may tell of, without what its own alerts could change
    /// again and again.
    async fn rows(&mut self, path: &Path) -> Result<Rows> {
        let mut read = self.every_row(path).await?;
        let own_alerts = self.watch_alerts(&read.rows).await?;
        let mut rows = Vec::with_capacity(read.rows.len());
        for row in read.rows {
            let left_out = match &row.entity {
                Entity::Space { id, .. } => id == self.owner || self.leaves_out(path, id).await,
                Entity::Alert { number } => own_alerts.contains(number),
                _ => false,
            };
            if !left_out {
                rows.push(row);
            }
        }
        read.rows = rows;
        Ok(read)
    }

    /// The numbers of the alerts among `rows` that watches sent.
    async fn watch_alerts(&mut self, rows: &[ViewRow]) -> Result<Vec<u64>> {
        if !(rows.iter()).any(|row| matches!(row.entity, Entity::Alert { .. })) {
            return Ok(Vec::new());
        }
        let held = resolver::Alerts::held(&**self.manager, &self.caller).await?;
        let number = |alert: &Alert| alert.id.unsigned_abs();
        self.alerts
            .extend(held.iter().map(|alert| (number(alert), alert.seq)));
        Ok((held.iter())
            .filter(|alert| alert.kind == AlertKind::WatchChanged)
            .map(number)
            .collect())
    }

    /// Whether `path` follows turns that watches start in the space `id`.
    async fn leaves_out(&mut self, path: &Path, id: &SpaceId) -> bool {
        turns::follows(path) && self.woken(id).await
    }

    /// Whether watches start turns of the agent of the space `id`, which
    /// could start turns of the watches' own space in return. An alert to
    /// the user starts none.
    async fn woken(&mut self, id: &SpaceId) -> bool {
        if self.owner.is_root() {
            return false;
        }
        if let Some(woken) = self.woken.get(id) {
            return *woken;
        }
        let here = {
            let state = self.manager.store.state();
            shoal_store::spaces::exists(&state, id).then(|| turns::woken(&state, id))
        };
        let woken = match here {
            Some(woken) => woken,
            None => match self.manager.hub.spaces_away(&**self.manager).await {
                Ok(away) => (away.iter())
                    .flat_map(|away| &away.listed)
                    .any(|listed| listed.space.id == *id && listed.space.watches),
                Err(_) => true,
            },
        };
        self.woken.insert(id.clone(), woken);
        woken
    }

    /// An entity that is gone, or that the space may not read, is no row,
    /// as it is no member of a set.
    async fn every_row(&mut self, path: &Path) -> Result<Rows> {
        let mut read = Rows::default();
        let mut page = Page::default();
        loop {
            let viewing = Viewing {
                paths: std::slice::from_ref(path),
                layout: Layout::Summary,
                page: &page,
            };
            let rows =
                shoal_resolver::view_rows(&**self.manager, &self.caller, None, viewing).await;
            let rows = match rows {
                Ok(rows) => rows,
                Err(error) if Reason::of(&error) == Some(Reason::NotFound) => return Ok(read),
                Err(_) if self.root_access(path).await == Access::Refused => return Ok(read),
                Err(error) => return Err(error),
            };
            read.rows.extend(rows.rows);
            for source in rows.partial {
                if !read.partial.contains(&source) {
                    read.partial.push(source);
                }
            }
            match rows.next {
                Some(next) => page.after = Some(next),
                None => return Ok(read),
            }
        }
    }

    /// Whether the space reads what `path` starts from.
    async fn root_access(&mut self, path: &Path) -> Access {
        let Some(Root::Space(number)) = path.root() else {
            return Access::Reads;
        };
        match self.numbered(number).await {
            Ok(id) => self.access(&Identity::Space { id }).await,
            Err(_) => Access::Unknown,
        }
    }

    /// The items whose own activity tells what happened to them: those a
    /// path names whole, and those that left it, such as a PR that merged.
    fn watched_items(&self, wanted: &[Wanted], rows: &[Result<Rows>]) -> Vec<Lookup> {
        let mut lookups: HashMap<&ItemRef, Option<&Member>> = HashMap::new();
        for (wanted, rows) in wanted.iter().zip(rows) {
            let (None, Ok(rows)) = (&wanted.path.member, rows) else {
                continue;
            };
            for row in &rows.rows {
                if let Entity::Item { url } = &row.entity {
                    lookups.entry(url).or_default();
                }
            }
            for member in &wanted.members {
                if let Identity::Item { url } = &member.identity {
                    lookups.insert(url, Some(member));
                }
            }
        }
        (lookups.into_iter())
            .map(|(item, member)| Lookup {
                item: item.clone(),
                known: member.and_then(known_snapshot),
            })
            .collect()
    }

    async fn read_items(&mut self, items: Vec<Lookup>) {
        let links = &self.manager.links;
        let selection = Selection::default();
        self.items = stream::iter(items)
            .map(|lookup| {
                let selection = &selection;
                async move {
                    let item = lookup.item.clone();
                    let read = links.item_activity(vec![lookup], selection).await;
                    let snapshot = (read.ok())
                        .and_then(|mut read| read.pop())
                        .map(|(_, snapshot)| snapshot)
                        .filter(|snapshot| !snapshot.unread());
                    (item, snapshot.map(Box::new))
                }
            })
            .buffer_unordered(ITEMS_AT_ONCE)
            .collect()
            .await;
    }

    async fn reading(&mut self, wanted: Wanted, rows: Rows) -> Result<Reading> {
        let Wanted { path, members } = wanted;
        let mut reading = Reading {
            partial: rows.partial,
            ..Reading::default()
        };
        for row in rows.rows {
            let identity = self.identity(&row.entity).await?;
            let held = members.iter().find(|held| held.identity == identity);
            let found = self.found(&path, row, identity, held).await;
            reading.found.push(found);
        }
        let root = self.root_access(&path).await;
        for held in &members {
            if (reading.found.iter()).any(|found| found.identity == held.identity) {
                continue;
            }
            let access = match root {
                Access::Refused => Access::Refused,
                Access::Reads | Access::Unknown => self.access(&held.identity).await,
            };
            let access = match &held.identity {
                // It stays, though nothing tells of it.
                Identity::Space { id }
                    if access == Access::Reads && self.leaves_out(&path, id).await =>
                {
                    Access::Unknown
                }
                _ => access,
            };
            let activity = match access {
                Access::Reads => self.activity(&path, &held.identity, None, Some(held)).await,
                Access::Refused | Access::Unknown => Activity::None,
            };
            reading.missing.push(Missing {
                identity: held.identity.clone(),
                access,
                activity,
            });
        }
        Ok(reading)
    }

    async fn found(
        &mut self,
        path: &Path,
        row: ViewRow,
        identity: Identity,
        held: Option<&Member>,
    ) -> Found {
        let facts = self.facts(path, &row).await;
        let activity = self
            .activity(path, &identity, Some(row.selector), held)
            .await;
        Found {
            name: match &row.entity {
                Entity::Space { name, .. } => Some(name.to_string()),
                Entity::Machine { name, .. } | Entity::Repository { name, .. } => {
                    Some(name.clone())
                }
                _ => row.line.as_ref().and_then(|line| line.name()),
            },
            identity,
            selector: row.selector,
            facts,
            activity,
        }
    }

    async fn facts(&mut self, path: &Path, row: &ViewRow) -> Option<Facts> {
        match &path.member {
            None => {
                let facts = row.line.as_ref().and_then(Facts::of_line)?;
                Some(match &row.entity {
                    Entity::Space { id, .. } if self.woken(id).await => facts.without_turns(),
                    _ => facts,
                })
            }
            Some(Named::Property(_)) => row.error.is_none().then(|| Facts::of_fields(&row.fields)),
            // Its entries are events.
            Some(Named::Section(Section::Log)) => Some(Facts::default()),
            Some(Named::Section(section)) => {
                let content = self.section(row.selector, *section).await.ok()?;
                Some(Facts::of_content(&content))
            }
            Some(Named::Entry { section, name }) => {
                let entry = self.entry(row.selector, *section, name).await.ok()?;
                Some(entry.as_ref().map(Facts::of_content).unwrap_or_default())
            }
            Some(Named::Lease { kind, name }) => {
                let lease = self.entry(row.selector, kind.section(), name).await.ok()?;
                Some(lease.as_ref().map(Facts::of_content).unwrap_or_default())
            }
            Some(Named::LeaseValue { kind, name, field }) => {
                let lease = self.entry(row.selector, kind.section(), name).await.ok()?;
                Some(match lease {
                    Some(Content::Leases(leases)) => Facts::of_lease_value(&leases, *field),
                    Some(_) | None => Facts::default(),
                })
            }
        }
    }

    /// The entry `name` of a section; none where it holds none of that name.
    async fn entry(
        &self,
        selector: Selector,
        section: Section,
        name: &str,
    ) -> Result<Option<Content>> {
        let content = self.section(selector, section).await?;
        Ok(content.entry(name).ok())
    }

    async fn section(&self, selector: Selector, section: Section) -> Result<Content> {
        overviews::section(self.manager, &self.caller, selector, section, None).await
    }

    /// What the history of an entity tells since the watch `held` it. An
    /// entity that left the path has no `selector`.
    async fn activity(
        &mut self,
        path: &Path,
        identity: &Identity,
        selector: Option<Selector>,
        held: Option<&Member>,
    ) -> Activity {
        let follow = match &path.member {
            None => Follow::WORK,
            Some(Named::Section(Section::Log)) => Follow::LOG,
            Some(_) => return Activity::None,
        };
        let events = match (identity, selector) {
            (Identity::Item { url }, _) => {
                return match self.items.get(url) {
                    Some(Some(snapshot)) => Activity::Item(snapshot.clone()),
                    Some(None) | None => Activity::Unread,
                };
            }
            (Identity::Space { id }, selector) => {
                self.space_events(id, selector, follow, held).await
            }
            (Identity::Thread { .. }, Some(selector)) => self.posts(selector, held).await,
            _ => return Activity::None,
        };
        events.map_or(Activity::Unread, Activity::Events)
    }

    async fn space_events(
        &mut self,
        id: &SpaceId,
        selector: Option<Selector>,
        follow: Follow,
        held: Option<&Member>,
    ) -> Result<Events> {
        let follow = match self.woken(id).await {
            true => follow.without_turns(),
            false => follow,
        };
        let here = shoal_store::spaces::exists(&self.manager.store.state(), id);
        match (here, selector) {
            (true, _) => self.events_here(id, follow, held).await,
            (false, Some(selector)) => self.events_elsewhere(id, selector, follow, held).await,
            // Its log outlives a removed space here for a while.
            (false, None) => self.events_here(id, follow, held).await,
        }
    }

    async fn events_here(
        &self,
        id: &SpaceId,
        follow: Follow,
        held: Option<&Member>,
    ) -> Result<Events> {
        let source = resolver::Machines::here(&**self.manager).await?;
        let source = source.as_str().to_owned();
        let store = &self.manager.store;
        let Some(last) = held.and_then(|held| position(held, &source)) else {
            return Ok(Events {
                last: self.started.context("the log could not be read")?,
                source,
                texts: Vec::new(),
                kept: Kept::Whole,
                late: false,
            });
        };
        let after = EventCursor::new(last);
        let kinds = follow.kinds();
        let read = events::of_space_after(store, id.clone(), kinds, after, EVENTS).await?;
        Ok(Events {
            source,
            last: (read.events.last()).map_or(last, |entry| entry.id().id()),
            texts: (read.events.iter())
                .filter_map(|entry| follow.text(entry))
                .collect(),
            kept: match read.deleted {
                true => Kept::Unsure,
                false => Kept::Whole,
            },
            late: false,
        })
    }

    async fn events_elsewhere(
        &self,
        id: &SpaceId,
        selector: Selector,
        follow: Follow,
        held: Option<&Member>,
    ) -> Result<Events> {
        let space = shoal_protocol::space_names::SpaceSelector::id(id);
        let (machine, _) = (self.manager.hub.machine_of(&**self.manager, &space).await?)
            .context("the hub lists the space on no machine")?;
        let source = machine.id.as_str().to_owned();
        let limit = Some(EVENTS_ELSEWHERE);
        let content =
            overviews::section(self.manager, &self.caller, selector, Section::Log, limit).await?;
        let Content::Log { entries } = content else {
            bail!("a log read answered with another section");
        };
        let number = |entry: &shoal_protocol::log::LogEntry| entry.id().id();
        let newest = entries.last().map_or(0, number);
        let Some(last) = held.and_then(|held| position(held, &source)) else {
            return Ok(Events {
                source,
                last: newest,
                texts: Vec::new(),
                kept: Kept::Whole,
                late: true,
            });
        };
        let full = entries.len() == EVENTS_ELSEWHERE as usize;
        Ok(Events {
            source,
            last: newest.max(last),
            kept: Kept::since(last, entries.first().map(number), full),
            late: true,
            texts: (entries.iter())
                .filter(|entry| number(entry) > last)
                .filter_map(|entry| follow.text(entry))
                .collect(),
        })
    }

    async fn posts(&self, selector: Selector, held: Option<&Member>) -> Result<Events> {
        let Selector::Thread(SpaceItem {
            space: Some(space),
            number: item,
        }) = selector
        else {
            bail!("{selector} names no thread of a space");
        };
        let number = ItemNumber { space, item };
        let thread = resolver::NumberedItems::thread(&**self.manager, &self.caller, number).await?;
        let source = "posts".to_owned();
        let last = held.and_then(|held| position(held, &source));
        let texts = (thread.posts.iter())
            .filter(|post| last.is_some_and(|last| i64::from(post.number) > last))
            .map(|post| {
                let text = shoal_text::cut_bytes(post.post.text.clone(), POST_BYTES);
                format!("post{}: {text}", post.number)
            })
            .collect();
        Ok(Events {
            last: (thread.posts.last()).map_or(0, |post| post.number.into()),
            source,
            texts,
            kept: Kept::Whole,
            late: true,
        })
    }

    async fn identity(&mut self, entity: &Entity) -> Result<Identity> {
        Ok(match entity {
            Entity::Space { id, .. } => Identity::Space { id: id.clone() },
            Entity::Machine { id, .. } => Identity::Machine { id: id.clone() },
            Entity::Repository { id, .. } => Identity::Repository { id: id.clone() },
            Entity::Alert { number } => Identity::Alert {
                seq: (self.alerts.get(number).copied())
                    .with_context(|| format!("no alert {number}"))?,
            },
            Entity::Item { url } => Identity::Item { url: url.clone() },
            Entity::Thread { number } => Identity::Thread {
                space: self.numbered(number.space).await?,
                number: number.item,
            },
            Entity::Approval { number } => Identity::Approval {
                space: self.numbered(number.space).await?,
                number: number.item,
            },
            Entity::ThreadPost { thread, number } => Identity::ThreadPost {
                space: self.numbered(thread.space).await?,
                thread: thread.item,
                number: *number,
            },
            Entity::ItemPost { url, number } => Identity::ItemPost {
                url: url.clone(),
                number: *number,
            },
            Entity::Review { workspace, number } => Identity::Review {
                workspace: workspace.clone(),
                number: *number,
            },
            Entity::PrReview { url, number } => Identity::PrReview {
                url: url.clone(),
                number: *number,
            },
        })
    }

    async fn numbered(&mut self, number: SpaceNumber) -> Result<SpaceId> {
        if let Some(id) = self.owners.get(&number) {
            return Ok(id.clone());
        }
        let found = resolver::Spaces::numbered(&**self.manager, number).await?;
        let id = found
            .with_context(|| format!("no space {}", number.get()))?
            .id;
        self.owners.insert(number, id.clone());
        Ok(id)
    }

    /// Whether the space reads everything `watches` name and `untold` now,
    /// after the reads that found it.
    async fn access_to_all(
        &mut self,
        watches: &[Result<Reading>],
        untold: Vec<Identity>,
    ) -> Vec<(Identity, Access)> {
        self.access.clear();
        let mut named = untold;
        for reading in watches.iter().flatten() {
            named.extend(reading.found.iter().map(|found| found.identity.clone()));
            named.extend(reading.missing.iter().map(|gone| gone.identity.clone()));
        }
        let mut decided = Vec::with_capacity(named.len());
        for identity in named {
            let access = self.access(&identity).await;
            decided.push((identity, access));
        }
        decided
    }

    async fn access(&mut self, identity: &Identity) -> Access {
        let key = identity.to_string();
        if let Some(access) = self.access.get(&key) {
            return *access;
        }
        let access = match identity {
            Identity::Alert { seq } => self.reads_alert(*seq).await,
            identity => match identity.space() {
                Some(space) => self.reads_space(space).await,
                // Every space reads the machines, the repositories and
                // their items.
                None => Access::Reads,
            },
        };
        self.access.insert(key, access);
        access
    }

    async fn reads_space(&self, id: &SpaceId) -> Access {
        let through = match self.manager.numbered_space(id).await {
            Err(_) => return Access::Unknown,
            Ok(Some(_)) => id.clone(),
            Ok(None) => match self.manager.nearest_existing(id).await {
                Ok(above) => above,
                Err(_) => return Access::Unknown,
            },
        };
        let message = "the watch may not read the space".to_owned();
        let reads = resolver::Reach::ensure_reads(&**self.manager, &self.caller, &through, message);
        match reads.await {
            Ok(()) => Access::Reads,
            Err(error) => match Reason::of(&error) {
                Some(Reason::NotFound | Reason::MachineUnreachable) => Access::Unknown,
                _ => Access::Refused,
            },
        }
    }

    async fn reads_alert(&self, seq: i64) -> Access {
        let exists = {
            let state = self.manager.store.state();
            alerts::every(&state).iter().any(|kept| kept.seq == seq)
        };
        if !exists {
            return Access::Reads;
        }
        match resolver::Alerts::held(&**self.manager, &self.caller).await {
            Ok(held) if held.iter().any(|alert| alert.seq == seq) => Access::Reads,
            Ok(_) => Access::Refused,
            Err(_) => Access::Unknown,
        }
    }
}

/// How far the watch read the history `source` of the entity.
fn position(held: &Member, source: &str) -> Option<i64> {
    match &held.position {
        Some(Position::Event { source: read, last }) if read == source => Some(*last),
        _ => None,
    }
}

fn known_snapshot(held: &Member) -> Option<Snapshot> {
    match &held.position {
        Some(Position::Item { state, record }) => Some(record.snapshot.clone().with_state(*state)),
        _ => None,
    }
}
