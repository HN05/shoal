//! The view subscriptions and listings read: every protocol record of
//! this machine, derived from the store's records and kept current by the
//! batches its commits publish, as `docs/design/daemon.md` describes under
//! Subscriptions.
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::Result;
use shoal_coordination::edits::records::EditBodies;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::change_log::Sequence;
use shoal_protocol::subscriptions::changes::{Affected, Changes, Member};
use shoal_protocol::subscriptions::cursors::LogId;
use shoal_protocol::subscriptions::records::{Record, SpaceRecord};
use shoal_protocol::subscriptions::replica::{CopyKey, Every, Replica};
use shoal_store::{Batch, State};
use tokio::sync::broadcast;
use tokio::sync::broadcast::error::TryRecvError;

use shoal_spaces::SpaceReader;
use shoal_store::Store;

use derive::{Derived, Deriving};
use subjects::Subjects;

mod agents;
mod derive;
mod links;
mod listings;
mod subjects;

#[cfg(test)]
mod tests;

/// How long after its last change the view derives again the records of
/// the spaces whose agents sleep, whose details a deadline or the config
/// may change.
pub(super) const ASLEEP_REFRESH: std::time::Duration = std::time::Duration::from_secs(30);

/// How many batches of changes a subscription may fall behind before it
/// compares what it sent with the view's records instead.
const KEPT_CHANGES: usize = 256;

/// The view, shared by every request and subscription.
pub(crate) struct View {
    store: Store,
    spaces: SpaceReader,
    log: LogId,
    applying: tokio::sync::Mutex<Applying>,
    current: std::sync::Mutex<Arc<Current>>,
    changes: broadcast::Sender<Arc<Changes>>,
    sleeping: AtomicBool,
}

/// The view's records as of one commit of the store, and the number its
/// log gave the last batch it applied.
#[derive(Clone)]
pub(crate) struct Current {
    pub sequence: Sequence,
    pub records: Replica,
}

impl Default for Current {
    fn default() -> Self {
        Self {
            sequence: Sequence::START,
            records: Replica::default(),
        }
    }
}

/// What applying batches keeps: the store's batches it has yet to apply,
/// the state it applied last and what it derived from it.
struct Applying {
    /// None until the view first derives its records, and again after a
    /// failure, which derives them anew.
    batches: Option<broadcast::Receiver<Arc<Batch>>>,
    /// The batches received and not applied yet, which a cancelled read
    /// leaves for the next.
    waiting: VecDeque<Arc<Batch>>,
    state: Option<Arc<State>>,
    /// The number of the last batch the view applied, in its own log.
    numbered: Sequence,
    records: Replica,
    subjects: Subjects,
    /// The spaces whose agents sleep, whose records show what time and the
    /// config decide as well as the store, which every batch derives again.
    asleep: BTreeSet<SpaceId>,
    bodies: HashMap<i64, EditBodies>,
}

impl Default for Applying {
    fn default() -> Self {
        Self {
            batches: None,
            waiting: VecDeque::new(),
            state: None,
            numbered: Sequence::START,
            records: Replica::default(),
            subjects: Subjects::default(),
            asleep: BTreeSet::new(),
            bodies: HashMap::new(),
        }
    }
}

impl View {
    /// A view with a log of its own, so a replica never resumes from a
    /// batch an earlier view numbered.
    pub fn new(store: Store, spaces: SpaceReader) -> Self {
        Self {
            store,
            spaces,
            log: LogId::generate(),
            applying: Default::default(),
            current: Default::default(),
            changes: broadcast::channel(KEPT_CHANGES).0,
            sleeping: AtomicBool::new(false),
        }
    }

    pub fn log(&self) -> &LogId {
        &self.log
    }

    /// Each later batch of changes the view applies that changes a record.
    pub fn changes(&self) -> broadcast::Receiver<Arc<Changes>> {
        self.changes.subscribe()
    }

    /// The records as of the store's latest commit, once the view applied
    /// every batch the store published before this call.
    pub async fn current(&self) -> Result<Arc<Current>> {
        let mut applying = self.applying.lock().await;
        applying.catch_up(&self.source()).await?;
        drop(applying);
        Ok(self.current.lock().unwrap().clone())
    }

    /// Derive again the records of the spaces whose agents sleep, which
    /// time and the config change without a commit.
    pub async fn refresh(&self) -> Result<()> {
        self.forget_removed(async { Ok(None) }).await.map(|_| ())
    }

    /// Refresh references to a removed space before applying another batch.
    /// Event deletion alone publishes no batch.
    pub async fn forget_removed(
        &self,
        forget: impl Future<Output = Result<Option<SpaceId>>>,
    ) -> Result<bool> {
        let mut applying = self.applying.lock().await;
        let source = self.source();
        applying.catch_up(&source).await?;
        let forgotten = forget.await?;
        let changed = forgotten.is_some();
        let also = forgotten.into_iter().map(Affected::Members).collect();
        let refreshed = applying.refresh(&source, also).await;
        if refreshed.is_err() {
            applying.batches = None;
        }
        refreshed.map(|()| changed)
    }

    fn source(&self) -> Source<'_> {
        Source {
            store: &self.store,
            spaces: self.spaces.snapshot(),
            changes: &self.changes,
            current: &self.current,
            sleeping: &self.sleeping,
        }
    }

    /// Whether the agent of any space the view applied last sleeps.
    fn sleeping(&self) -> bool {
        self.sleeping.load(Ordering::Relaxed)
    }
}

/// Where the view derives its records from, and where it publishes them.
struct Source<'a> {
    store: &'a Store,
    spaces: SpaceReader,
    changes: &'a broadcast::Sender<Arc<Changes>>,
    current: &'a std::sync::Mutex<Arc<Current>>,
    sleeping: &'a AtomicBool,
}

impl Source<'_> {
    /// Publish the records `applying` holds and the `changes` that made
    /// them, before the view awaits anything more, so a cancelled read
    /// loses no change it applied.
    fn publish(&self, applying: &Applying, changes: Changes) {
        let current = Current {
            sequence: applying.numbered,
            records: applying.records.clone(),
        };
        *self.current.lock().unwrap() = Arc::new(current);
        (self.sleeping).store(!applying.asleep.is_empty(), Ordering::Relaxed);
        if !changes.changes.is_empty() {
            let _ = self.changes.send(Arc::new(changes));
        }
    }
}

impl Applying {
    /// The store's sequence number of the state the view applied last.
    fn applied_through(&self) -> Sequence {
        self.state
            .as_ref()
            .map_or(Sequence::START, |state| state.sequence())
    }

    /// The view's number for the next batch it applies, which never
    /// repeats, as the store's sequence number does across a refresh.
    fn number(&mut self) -> Sequence {
        self.numbered = Sequence::new(self.numbered.get() + 1);
        self.numbered
    }

    /// Apply every batch the store published since the last call, and
    /// publish the changes each made of the records. A failure leaves the
    /// view to derive its records anew.
    async fn catch_up(&mut self, source: &Source<'_>) -> Result<()> {
        let caught_up = self.apply_published(source).await;
        if caught_up.is_err() {
            self.batches = None;
        }
        caught_up
    }

    async fn apply_published(&mut self, source: &Source<'_>) -> Result<()> {
        loop {
            if self.batches.is_none() {
                // Receive before reading the state, so no batch falls
                // between, and keep the receiver once the records hold it.
                let batches = source.store.batches();
                let changes = self.derive_anew(source, source.store.state()).await?;
                (self.batches, self.waiting) = (Some(batches), VecDeque::new());
                source.publish(self, changes);
            }
            if self.receive() {
                break;
            }
            self.batches = None;
        }
        while let Some(batch) = self.waiting.front().cloned() {
            if batch.sequence() > self.applied_through() {
                let changes = self.apply(source, &batch, Vec::new()).await?;
                source.publish(self, changes);
                #[cfg(any(test, feature = "test-support"))]
                self.check(source).await?;
            }
            self.waiting.pop_front();
        }
        Ok(())
    }

    /// Take every batch published since into those waiting, and say whether
    /// none were missed.
    fn receive(&mut self) -> bool {
        let Some(batches) = &mut self.batches else {
            return false;
        };
        loop {
            match batches.try_recv() {
                Ok(batch) => self.waiting.push_back(batch),
                Err(TryRecvError::Lagged(_)) => return false,
                Err(TryRecvError::Empty | TryRecvError::Closed) => return true,
            }
        }
    }

    /// Derive again what `batch` affects, and `also`, from the state it
    /// left.
    async fn apply(
        &mut self,
        source: &Source<'_>,
        batch: &Batch,
        also: Vec<Affected>,
    ) -> Result<Changes> {
        let before = self.state.clone().unwrap_or_else(|| batch.state.clone());
        let affected = (batch.changed.iter())
            .flat_map(|(kind, key)| shoal_store::affected(&before, &batch.state, kind, key));
        let mut subjects = self.subjects.expand(affected.chain(also));
        subjects.extend(self.asleep.iter().cloned().map(Affected::Space));
        let mut derived = self
            .derive(source, batch.state.clone(), Some(subjects.clone()))
            .await?;
        let below = self.relatives_of_changed(&batch.state, &derived, &subjects);
        if !below.is_empty() {
            derived.extend(
                self.derive(source, batch.state.clone(), Some(below))
                    .await?,
            );
        }
        self.note_asleep(&derived);
        let mut changes = Vec::new();
        for (subject, derived) in derived {
            changes.extend(self.subjects.replace(subject, derived));
        }
        let changes = Changes {
            machine: None,
            sequence: self.number(),
            changes,
        };
        let applied = self.records.apply(&changes, &Every);
        self.state = Some(batch.state.clone());
        Ok(Changes {
            changes: applied,
            ..changes
        })
    }

    /// Keep which spaces of `derived` have agents that sleep.
    fn note_asleep(&mut self, derived: &[(Affected, Derived)]) {
        for (subject, derived) in derived {
            let Affected::Space(id) = subject else {
                continue;
            };
            let asleep = derived.members.iter().any(|member| {
                matches!(&member.record, Record::Space(record) if record.space.asleep.is_some())
            });
            match asleep {
                true => self.asleep.insert(id.clone()),
                false => self.asleep.remove(id),
            };
        }
    }

    /// Derive again the records of the spaces whose agents sleep, and what
    /// `also` affects, from the state the view applied last, as what no
    /// commit changes changes them.
    async fn refresh(&mut self, source: &Source<'_>, also: Vec<Affected>) -> Result<()> {
        let Some(state) = self.state.clone() else {
            return Ok(());
        };
        if self.asleep.is_empty() && also.is_empty() {
            return Ok(());
        }
        let batch = Batch {
            state,
            changed: Vec::new(),
        };
        let changes = self.apply(source, &batch, also).await?;
        source.publish(self, changes);
        Ok(())
    }

    /// The subjects whose records show what changed of the subjects
    /// `derived` holds, but those `subjects` derived already: those that
    /// show a thread derived again, whose number may have changed, the
    /// spaces below a space whose name, state or completion changed, which
    /// their states read, and every subject that names a space whose name
    /// or branch changed, its parent and children among them.
    fn relatives_of_changed(
        &self,
        state: &State,
        derived: &[(Affected, Derived)],
        subjects: &BTreeSet<Affected>,
    ) -> BTreeSet<Affected> {
        let mut relatives = BTreeSet::new();
        for (subject, _) in derived {
            if let Affected::Thread(id) = subject {
                relatives.extend(self.subjects.showing_thread(*id));
            }
        }
        for member in subjects::members(derived) {
            let Record::Space(now) = &member.record else {
                continue;
            };
            let before = match self.records.get(&CopyKey::new(None, member.record.key())) {
                Some(Member {
                    record: Record::Space(before),
                    ..
                }) => Some(before),
                _ => None,
            };
            let id = &now.space.id;
            if before.is_none_or(|before| read_below(before) != read_below(now)) {
                let below = shoal_store::tree::subtree(state, id).into_iter().skip(1);
                relatives.extend(below.map(Affected::Space));
            }
            if before.is_none_or(|before| named(before) != named(now)) {
                let naming = self.subjects.expand([Affected::Members(id.clone())]);
                relatives.extend(
                    naming
                        .into_iter()
                        .filter(|subject| *subject != Affected::Space(id.clone())),
                );
                let family = (now.space.parent.iter().chain(&now.space.children))
                    .map(|relative| Affected::Space(relative.id.clone()));
                relatives.extend(family);
            }
        }
        relatives.retain(|subject| !subjects.contains(subject));
        relatives
    }

    /// Derive every record from `state`, and return what that changed of
    /// the records the view held.
    async fn derive_anew(&mut self, source: &Source<'_>, state: Arc<State>) -> Result<Changes> {
        let derived = self.derive(source, state.clone(), None).await?;
        let threads: HashSet<i64> = (derived.iter())
            .filter_map(|(subject, _)| match subject {
                Affected::Thread(id) => Some(*id),
                _ => None,
            })
            .collect();
        self.bodies.retain(|id, _| threads.contains(id));
        let members: Vec<_> = subjects::members(&derived).cloned().collect();
        self.asleep.clear();
        self.note_asleep(&derived);
        let mut subjects = Subjects::default();
        for (subject, derived) in derived {
            let _ = subjects.replace(subject, derived);
        }
        self.subjects = subjects;
        let sequence = self.number();
        let changes = self.records.replace(None, sequence, members, &Every);
        self.state = Some(state);
        Ok(Changes {
            machine: None,
            sequence,
            changes,
        })
    }

    /// The records of `subjects`, or of every subject without them, as
    /// `state` holds them.
    async fn derive(
        &mut self,
        source: &Source<'_>,
        state: Arc<State>,
        subjects: Option<BTreeSet<Affected>>,
    ) -> Result<Vec<(Affected, Derived)>> {
        let bodies = std::mem::take(&mut self.bodies);
        let (derived, bodies) = derived_at(source, state, subjects, bodies).await?;
        self.bodies = bodies;
        Ok(derived)
    }

    /// Fail, naming the record, when the view's records differ from every
    /// record derived anew from the state it applied, which a kind whose
    /// changes miss a record they affect leaves behind.
    #[cfg(any(test, feature = "test-support"))]
    async fn check(&self, source: &Source<'_>) -> Result<()> {
        let Some(state) = self.state.clone() else {
            return Ok(());
        };
        let sequence = state.sequence();
        let (derived, _) = derived_at(source, state, None, HashMap::new()).await?;
        let mut expected = Replica::default();
        let members = subjects::members(&derived).cloned();
        expected.replace(None, sequence, members, &Every);
        if let Some(differing) = self.records.differing(&expected) {
            let held = self.records.get(&differing);
            let derived = expected.get(&differing);
            eprintln!(
                "the view's record {differing:?} at store sequence {sequence} differs from the one \
                 derived from the state: the view holds {held:#?}, the state gives {derived:#?}; \
                 a kind whose changes affect it misses it in `affects`"
            );
            std::process::abort();
        }
        Ok(())
    }
}

/// What a space's state reads of the spaces above it: their names, states
/// and completions.
fn read_below(record: &SpaceRecord) -> impl PartialEq + use<'_> {
    let space = &record.space;
    (&space.name, &space.space_state, &space.completion)
}

/// What its parent's and children's records name of a space: its name and
/// its branch.
fn named(record: &SpaceRecord) -> impl PartialEq + use<'_> {
    let worktree = record.space.workdir.worktree();
    (
        &record.space.name,
        worktree.map(|worktree| &worktree.branch),
    )
}

/// The records of `subjects`, or of every subject, as `state` holds them,
/// with each thread's edit bodies from `bodies`, which it returns.
async fn derived_at(
    source: &Source<'_>,
    state: Arc<State>,
    subjects: Option<BTreeSet<Affected>>,
    mut bodies: HashMap<i64, EditBodies>,
) -> Result<(Vec<(Affected, Derived)>, HashMap<i64, EditBodies>)> {
    let spaces = source.spaces.clone();
    let derive = move |read: &shoal_store::Read<'_>| {
        let mut deriving = Deriving {
            spaces: &spaces,
            read,
            bodies: &mut bodies,
        };
        let derived = match subjects {
            Some(subjects) => (subjects.into_iter())
                .map(|subject| Ok((subject.clone(), deriving.subject(&subject)?)))
                .collect::<Result<Vec<_>>>()?,
            None => deriving.everything()?,
        };
        Ok((derived, bodies))
    };
    source.store.read_history_at(state, derive).await
}

/// Keep the view current, so its subscribers hear each change soon after
/// its commit.
pub(super) async fn keep_current(view: Arc<View>) {
    keep_current_while_held(Arc::downgrade(&view)).await;
}

/// [`keep_current`] until the last handle to the view goes, as a test's
/// manager drops it to open its state again.
pub(super) async fn keep_current_while_held(view: std::sync::Weak<View>) {
    let Some(mut log) = view.upgrade().map(|view| view.store.watch_log()) else {
        return;
    };
    loop {
        let Some(sleeping) = view.upgrade().map(|view| view.sleeping()) else {
            return;
        };
        let refresh = tokio::select! {
            changed = log.changed() => match changed {
                Ok(()) => false,
                Err(_) => return,
            },
            () = tokio::time::sleep(ASLEEP_REFRESH), if sleeping => true,
        };
        let Some(held) = view.upgrade() else {
            return;
        };
        let kept = match refresh {
            true => held.refresh().await,
            false => held.current().await.map(|_| ()),
        };
        if let Err(error) = kept {
            super::log!("view: {error:#}");
        }
    }
}
