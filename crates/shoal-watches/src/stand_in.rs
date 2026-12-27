//! A world of entities that tests script, for the watches to read.
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Result, bail};
use futures_util::future::BoxFuture;
use shoal_daemon_base::alerts::{self, About, NewAlert};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::alerts::{AlertKind, MarkedAlert};
use shoal_protocol::following::Pace;
use shoal_protocol::watches::{SavedWatch, WatchedChanges};
use shoal_selectors::{Path, Root};
use shoal_store::test_support::seeds;
use shoal_store::{State, Write};

use crate::Watches;
use crate::daemon::{Agents, Daemon, Entities, Place, Reads, Records, Roots, Wanted};
use crate::facts::Facts;
use crate::identity::Identity;
use crate::observe::{Access, Activity, Events, Found, Kept, Missing, Reading};
use crate::records::{Member, Position};

const TESTED: shoal_store::Schemas = &[&crate::SCHEMA, &shoal_daemon_base::SCHEMA];

pub(crate) fn path(text: &str) -> Path {
    let [path] = <[Path; 1]>::try_from(Path::parse_all(text).unwrap()).unwrap();
    path
}

pub(crate) fn space(id: &str) -> Identity {
    Identity::Space {
        id: SpaceId::from(id.to_owned()),
    }
}

/// An entity of the world, known by its name.
#[derive(Clone)]
struct Thing {
    identity: Identity,
    selector: String,
    facts: Vec<(String, String)>,
    /// The machine that numbers its events.
    source: String,
    events: Vec<String>,
    /// How many of its oldest events are deleted.
    expired: usize,
}

#[derive(Default)]
struct World {
    things: BTreeMap<String, Thing>,
    /// The names each path reaches.
    sets: HashMap<String, Vec<String>>,
    partial: Vec<String>,
    refused: HashSet<String>,
    unknown: HashSet<String>,
    failing: HashSet<String>,
    places: HashMap<String, Place>,
    announced: usize,
}

#[derive(Default)]
pub(crate) struct StandIn(Mutex<World>);

impl StandIn {
    fn change<T>(&self, change: impl FnOnce(&mut World) -> T) -> T {
        change(&mut self.0.lock().unwrap())
    }

    /// Add the space `name`, shown as `selector`.
    pub(crate) fn add(&self, name: &str, selector: &str, facts: &[(&str, &str)]) {
        let facts = (facts.iter())
            .map(|(fact, value)| ((*fact).to_owned(), (*value).to_owned()))
            .collect();
        let thing = Thing {
            identity: space(name),
            selector: selector.to_owned(),
            facts,
            source: "here".into(),
            events: Vec::new(),
            expired: 0,
        };
        self.change(|world| world.things.insert(name.to_owned(), thing));
    }

    /// Have `path` reach `names`.
    pub(crate) fn reach(&self, path: &str, names: &[&str]) {
        let names = names.iter().map(ToString::to_string).collect();
        self.change(|world| world.sets.insert(path.to_owned(), names));
    }

    fn thing(&self, name: &str, change: impl FnOnce(&mut Thing)) {
        self.change(|world| change(world.things.get_mut(name).expect("it was added")));
    }

    pub(crate) fn set(&self, name: &str, fact: &str, value: &str) {
        self.thing(name, |thing| {
            thing.facts.retain(|(name, _)| name != fact);
            thing.facts.push((fact.to_owned(), value.to_owned()));
        });
    }

    pub(crate) fn event(&self, name: &str, text: &str) {
        self.thing(name, |thing| thing.events.push(text.to_owned()));
    }

    /// Delete every event of `name` so far.
    pub(crate) fn expire(&self, name: &str) {
        self.thing(name, |thing| thing.expired = thing.events.len());
    }

    pub(crate) fn renumber(&self, name: &str, selector: &str) {
        self.thing(name, |thing| thing.selector = selector.to_owned());
    }

    pub(crate) fn move_to(&self, name: &str, machine: &str) {
        self.thing(name, |thing| {
            thing.source = machine.to_owned();
            thing.events.clear();
        });
    }

    pub(crate) fn refuse(&self, name: &str) {
        self.change(|world| world.refused.insert(space(name).to_string()));
    }

    pub(crate) fn allow(&self, name: &str) {
        self.change(|world| world.refused.remove(&space(name).to_string()));
    }

    pub(crate) fn lose_track(&self, name: &str) {
        self.change(|world| world.unknown.insert(space(name).to_string()));
    }

    pub(crate) fn find(&self, name: &str) {
        self.change(|world| world.unknown.remove(&space(name).to_string()));
    }

    /// Have the sources `sources` list only part of their members.
    pub(crate) fn partial(&self, sources: &[&str]) {
        let sources = sources.iter().map(ToString::to_string).collect();
        self.change(|world| world.partial = sources);
    }

    pub(crate) fn fail(&self, path: &str) {
        self.change(|world| world.failing.insert(path.to_owned()));
    }

    pub(crate) fn answer(&self, path: &str) {
        self.change(|world| world.failing.remove(path));
    }

    pub(crate) fn place(&self, name: &str, place: Place) {
        self.change(|world| world.places.insert(space(name).to_string(), place));
    }

    pub(crate) fn announced(&self) -> usize {
        self.change(|world| world.announced)
    }
}

impl World {
    fn access(&self, identity: &Identity) -> Access {
        let key = identity.to_string();
        match (self.unknown.contains(&key), self.refused.contains(&key)) {
            (true, _) => Access::Unknown,
            (_, true) => Access::Refused,
            _ => Access::Reads,
        }
    }

    fn reading(&self, wanted: &Wanted) -> Result<Reading> {
        let path = wanted.path.to_string();
        if self.failing.contains(&path) {
            bail!("{path} does not answer");
        }
        let mut reading = Reading {
            partial: self.partial.clone(),
            ..Reading::default()
        };
        for name in self.sets.get(&path).into_iter().flatten() {
            let thing = &self.things[name];
            if self.access(&thing.identity) != Access::Reads {
                continue;
            }
            let held = (wanted.members.iter()).find(|held| held.identity == thing.identity);
            reading.found.push(Found {
                identity: thing.identity.clone(),
                selector: thing.selector.parse().unwrap(),
                name: Some(name.clone()),
                facts: Some(Facts::from_pairs(&thing.facts)),
                activity: thing.activity(held),
            });
        }
        for held in &wanted.members {
            if !(reading.found.iter()).any(|found| found.identity == held.identity) {
                let access = self.access(&held.identity);
                let thing = (self.things.values()).find(|thing| thing.identity == held.identity);
                reading.missing.push(Missing {
                    identity: held.identity.clone(),
                    access,
                    activity: match (access, thing) {
                        (Access::Reads, Some(thing)) => thing.activity(Some(held)),
                        _ => Activity::None,
                    },
                });
            }
        }
        Ok(reading)
    }
}

impl Thing {
    fn activity(&self, held: Option<&Member>) -> Activity {
        let last = i64::try_from(self.events.len()).unwrap();
        let read = match held.and_then(|held| held.position.as_ref()) {
            Some(Position::Event { source, last }) if *source == self.source => {
                Some(usize::try_from(*last).unwrap())
            }
            _ => None,
        };
        Activity::Events(Events {
            source: self.source.clone(),
            last,
            texts: read.map_or_else(Vec::new, |read| {
                self.events[read.max(self.expired)..].to_vec()
            }),
            kept: match read.is_some_and(|read| read < self.expired) {
                true => Kept::Unsure,
                false => Kept::Whole,
            },
            late: false,
        })
    }
}

impl Daemon for StandIn {
    fn entities(&self) -> &dyn Entities {
        self
    }

    fn roots(&self) -> &dyn Roots {
        self
    }

    fn agents(&self) -> &dyn Agents {
        self
    }
}

impl Entities for StandIn {
    fn read<'a>(
        &'a self,
        _owner: &'a SpaceId,
        wanted: Vec<Wanted>,
        untold: Vec<Identity>,
    ) -> BoxFuture<'a, Reads> {
        let reads = self.change(|world| {
            let named = (wanted.iter())
                .flat_map(|wanted| wanted.members.iter().map(|held| held.identity.clone()))
                .chain(world.things.values().map(|thing| thing.identity.clone()))
                .chain(untold);
            Reads {
                access: named
                    .map(|identity| {
                        let access = world.access(&identity);
                        (identity, access)
                    })
                    .collect(),
                watches: wanted.iter().map(|wanted| world.reading(wanted)).collect(),
                pace: Pace {
                    apart: Duration::ZERO,
                    idle: Duration::from_secs(60),
                },
            }
        });
        Box::pin(async move { reads })
    }
}

impl Roots for StandIn {
    fn identify(&self, root: Root) -> BoxFuture<'_, Result<Identity>> {
        let selector = shoal_selectors::Selector::from(root).to_string();
        let found = self.change(|world| {
            (world.things.values())
                .find(|thing| thing.selector == selector)
                .map(|thing| thing.identity.clone())
        });
        Box::pin(async move { found.ok_or_else(|| anyhow::anyhow!("{selector} names nothing")) })
    }

    fn place<'a>(&'a self, root: &'a Identity) -> BoxFuture<'a, Place> {
        let place = self.change(|world| {
            if let Some(place) = world.places.get(&root.to_string()) {
                return *place;
            }
            (world.things.values())
                .find(|thing| thing.identity == *root)
                .and_then(|thing| {
                    let selector: shoal_selectors::Selector = thing.selector.parse().unwrap();
                    selector.root()
                })
                .map_or(Place::Gone, Place::At)
        });
        Box::pin(async move { place })
    }
}

impl Agents for StandIn {
    fn announce(&self, _owner: &SpaceId) {
        self.change(|world| world.announced += 1);
    }
}

#[derive(Default)]
pub(crate) struct Others {
    done: Mutex<HashSet<SpaceId>>,
    deaf: Mutex<bool>,
}

impl Records for Others {
    fn is_done(&self, _state: &State, id: &SpaceId) -> bool {
        self.done.lock().unwrap().contains(id)
    }

    fn offer(
        &self,
        tx: &Write<'_>,
        owner: &SpaceId,
        message: String,
    ) -> Result<Option<MarkedAlert>> {
        if *self.deaf.lock().unwrap() {
            return Ok(None);
        }
        let alert = NewAlert::shoal(AlertKind::WatchChanged, About::default(), message);
        let recipient = owner.clone().unless_root();
        let id = alerts::insert(tx, recipient.as_ref(), &alert, false)?;
        alerts::marked(&tx.state(), id).map(Some)
    }
}

/// The watches of the space `owner`.
pub(crate) struct Fixture {
    root: tempfile::TempDir,
    pub(crate) watches: Arc<Watches>,
    pub(crate) others: Arc<Others>,
    pub(crate) world: Arc<StandIn>,
    pub(crate) owner: SpaceId,
}

impl Fixture {
    pub(crate) async fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let others = Arc::new(Others::default());
        let watches = opened(root.path(), &others).await;
        let owner = SpaceId::from("owner".to_owned());
        let id = owner.clone();
        let seeded = (watches.store).write(move |tx| seeds::bare_space(tx, &id));
        seeded.await.unwrap();
        Self {
            root,
            watches,
            others,
            world: Arc::default(),
            owner,
        }
    }

    /// A daemon that starts again with what the last one stored.
    pub(crate) async fn restart(&mut self) {
        self.watches.store.shutdown().await;
        self.watches = opened(self.root.path(), &self.others).await;
    }

    pub(crate) async fn save(&self, paths: &str) {
        self.save_on(paths, r#"["added", "removed", "changed"]"#)
            .await;
    }

    pub(crate) async fn save_on(&self, paths: &str, on: &str) {
        let paths = Path::parse_all(paths).unwrap();
        let on: WatchedChanges = serde_json::from_str(on).unwrap();
        (self.watches)
            .save(&*self.world, &self.owner, paths, &on)
            .await
            .unwrap();
    }

    pub(crate) async fn look(&self) {
        self.watches.look(&*self.world, &self.owner).await.unwrap();
    }

    pub(crate) async fn listed(&self) -> Vec<SavedWatch> {
        self.watches.list(&*self.world, Some(&self.owner)).await
    }

    /// The messages the space has yet to read.
    pub(crate) fn unread(&self) -> Vec<String> {
        let state = self.watches.store.state();
        (alerts::unread_of(&state, Some(&self.owner)).into_iter())
            .map(|kept| alerts::shown_alert(&state, &kept).message)
            .collect()
    }

    /// Have the space read what it was told, which this returns.
    pub(crate) async fn read(&self) -> Vec<String> {
        let messages = self.unread();
        let owner = self.owner.clone();
        (self.watches.store)
            .write(move |tx| {
                for kept in alerts::unread_of(&tx.state(), Some(&owner)) {
                    let marked = MarkedAlert {
                        id: kept.id,
                        seq: kept.seq,
                    };
                    alerts::mark_read(tx, Some(&owner), marked);
                }
                Ok(())
            })
            .await
            .unwrap();
        messages
    }

    /// Look, and have the space read what that tells it.
    pub(crate) async fn told(&self) -> Vec<String> {
        self.look().await;
        self.read().await
    }

    /// Complete the space at `at`.
    pub(crate) async fn done(&self, at: i64) {
        self.others.done.lock().unwrap().insert(self.owner.clone());
        let (owner, at) = (
            self.owner.clone(),
            shoal_protocol::time::UnixTime::from_seconds(at),
        );
        (self.watches.store)
            .write(move |tx| {
                crate::suspend(tx, &owner, at);
                Ok(())
            })
            .await
            .unwrap();
    }

    pub(crate) fn undo(&self) {
        self.others.done.lock().unwrap().remove(&self.owner);
    }

    /// Remove the space at `at`, live or before its restore ended.
    pub(crate) async fn remove(&self, at: i64) {
        self.undo();
        let at = shoal_protocol::time::UnixTime::from_seconds(at);
        self.write(move |tx, owner| {
            seeds::removal_record(tx, owner, None);
            crate::keep(tx, owner, at);
            seeds::forget_space(tx, owner)
        })
        .await;
    }

    /// Bring the space back as far as the end of its removal record.
    pub(crate) async fn reopen(&self) {
        self.write(|tx, owner| {
            crate::reopen(tx, owner);
            seeds::forget_removal_record(tx, owner);
            seeds::bare_space(tx, owner)
        })
        .await;
    }

    /// End the restore of the space.
    pub(crate) async fn give_back(&self) {
        self.write(|tx, owner| {
            crate::restore(tx, owner);
            Ok(())
        })
        .await;
    }

    async fn write(
        &self,
        change: impl FnOnce(&Write<'_>, &SpaceId) -> Result<()> + Send + 'static,
    ) {
        let owner = self.owner.clone();
        (self.watches.store)
            .write(move |tx| change(tx, &owner))
            .await
            .unwrap();
    }

    /// Whether the space takes no alert.
    pub(crate) fn deafen(&self, deaf: bool) {
        *self.others.deaf.lock().unwrap() = deaf;
    }
}

async fn opened(root: &std::path::Path, others: &Arc<Others>) -> Arc<Watches> {
    let path = root.join("state.db");
    let store = shoal_store::test_support::unsynced_store_with(path, TESTED)
        .await
        .unwrap();
    Arc::new(Watches::new(
        store,
        Arc::default(),
        Arc::default(),
        others.clone(),
    ))
}
