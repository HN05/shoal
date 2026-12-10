//! The claims that order operations spanning I/O against the decisions they
//! conflict with: each is recorded in the store before its I/O starts and
//! names the daemon run that made it.
//! [`docs/design/daemon.md`](../../../../docs/design/daemon.md#claims) says
//! when an operation takes one.
use std::sync::Arc;

use anyhow::Result;
use backon::ExponentialBuilder;
use shoal_protocol::profile::{self, Kind, Source};
use shoal_retry::Delays;
use shoal_store::{Store, Write};
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio::time::{Duration, Instant};

use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};

use crate::gates::Gates;
use crate::log;
use crate::signals::Signals;

pub mod records;
#[cfg(test)]
mod tests;

shoal_states::states! {
    /// What a claim orders, which says what its subjects name.
    ClaimKind: Variants {
        /// A space's linked items, links, completion and polls against its
        /// cleanup, by space ID.
        SpaceItems => "space_items",
        /// A space's lifecycle against its permit hooks: a hook claims it
        /// exclusively, an operation shared, by space ID.
        SpaceResources => "space_resources",
        /// Announcing an approval request against withdrawing it, by the
        /// request's key.
        Announcement => "announcement",
        /// Changing an issue's assignees on its forge, by the issue's URL.
        IssueAssignees => "issue_assignees",
        /// Changing the dependencies that record blockers on an issue's
        /// forge, with what Shoal records of them, by the issue's URL.
        IssueDependencies => "issue_dependencies",
        /// Changing the sections that list blockers in an issue's or PR's
        /// body, with what Shoal records of them, by the item's identity.
        BlockerSections => "blocker_sections",
        /// Rewriting an issue's or PR's body, from its read to its write, so
        /// no rewrite loses another's, by the item's identity.
        ItemBody => "item_body",
        /// Reopening a removed space's record here against moving it to
        /// another machine, by space ID.
        RemovalRecord => "removal_record",
        /// Creating a workspace's worktree from its seed, which removal and
        /// setup wait for, by space ID.
        Creation => "creation",
        /// Registering, moving and removing repositories against what
        /// relies on the registered ones, under one subject.
        Registry => "registry",
        /// Firing triggers and the triggers' passes, so a trigger never
        /// fires twice for one time, under one subject.
        TriggerFiring => "trigger_firing",
        /// Rerunning the CI jobs Shoal ended and handing those cut off to
        /// the hub, so no job reruns twice, under one subject.
        JobReruns => "job_reruns",
        /// Claiming an admitted CI job, from its workspace's creation to
        /// its runner's launch, by queue entry ID.
        JobClaim => "job_claim",
        /// A pause's stop of this machine's work and hand-over of its
        /// spaces, which refuses an unpause, under one subject.
        PauseStop => "pause_stop",
        /// Pausing or unpausing this machine against the other, so an
        /// unpause never resumes admission under a new pause, under one
        /// subject.
        PauseChange => "pause_change",
        /// Recording a space's agent state report, with what it changes,
        /// against its other reports, by space ID.
        ReportOrder => "report_order",
        /// Closing a terminal place against moving its ownership to
        /// another space, by the place's host, server and ID.
        Place => "place",
        /// Admitting an agent to a space, until it is tracked, against
        /// recording the space's conversion, by space ID.
        AgentAdmission => "agent_admission",
        /// The agent queue's admission against what changes its entries,
        /// under one subject.
        QueueAdmission => "queue_admission",
        /// A review request's handoff to its reviewer, from the plan read
        /// to the reviewer's message, against another request of the same
        /// work, by the reviewed workspace's ID or the PR's URL.
        ReviewRequest => "review_request",
        /// Deciding on a space's restart, by a request or the daemon, by
        /// space ID.
        RestartDecision => "restart_decision",
        /// Carrying out the restart recorded for a space, until it ends,
        /// by space ID.
        RestartAction => "restart_action",
        /// Joining a hub against leaving it, under one subject.
        Membership => "membership",
        /// Renaming a member of the hub against telling the member its
        /// name, until it answers, by member ID.
        MemberName => "member_name",
        /// Delivering what the hub holds for a member, so a call a delivery
        /// finds sent was sent by an earlier daemon run, by member ID.
        HubDelivery => "hub_delivery",
        /// A machine's round of a kind of shared item, which compares its
        /// items with the hub's copies and takes them, by the kind's name.
        SharedRound => "shared_round",
        /// Uploading a package of a space to the hub, so a package built
        /// later arrives later, by space ID.
        PackageUpload => "package_upload",
        /// Carrying out a step of an operation its subsystem records, whose
        /// row names the claim, by the operation's subject.
        OperationStep => "operation_step",
        /// Restoring what an execution saved for `shoal resume`, from the
        /// restore's claim until its agent starts, by execution ID.
        SavedWork => "saved_work",
    }
}

shoal_states::states! {
    /// Whether a claim shares its subjects with other shared claims.
    ClaimMode {
        Shared => "shared",
        Exclusive => "exclusive",
    }
}

impl ClaimMode {
    /// Whether a claim of this mode conflicts with one held in `held`.
    pub fn conflicts_with(self, held: ClaimMode) -> bool {
        self == ClaimMode::Exclusive || held == ClaimMode::Exclusive
    }
}

/// The one subject of a registry claim.
pub const REGISTRY: &str = "registry";

/// The daemon run that records claims, which the next run releases at
/// startup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DaemonRun(String);

impl DaemonRun {
    pub fn new() -> Self {
        Self(uuid::Uuid::new_v4().to_string())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Default for DaemonRun {
    fn default() -> Self {
        Self::new()
    }
}

/// A recorded claim's ID, which a record that the claim's release clears
/// keeps as its number.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    serde::Serialize,
    serde::Deserialize,
    schemars::JsonSchema,
)]
#[serde(transparent)]
pub struct ClaimId(i64);

#[cfg(any(test, feature = "test-support"))]
impl ClaimId {
    /// The claim `id`, which a test names without recording it.
    pub fn for_test(id: i64) -> Self {
        Self(id)
    }
}

/// The claim's ID as its row keeps it, which an operation's record names.
impl From<ClaimId> for i64 {
    fn from(claim: ClaimId) -> Self {
        claim.0
    }
}

impl rusqlite::ToSql for ClaimId {
    fn to_sql(&self) -> rusqlite::Result<rusqlite::types::ToSqlOutput<'_>> {
        self.0.to_sql()
    }
}

/// A column that references a claim, which its row reads back to release it.
impl rusqlite::types::FromSql for ClaimId {
    fn column_result(value: rusqlite::types::ValueRef<'_>) -> rusqlite::types::FromSqlResult<Self> {
        i64::column_result(value).map(Self)
    }
}

/// What a claim covers: its kind, its mode and its subjects, which it takes
/// all at once or not at all.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wanted {
    pub kind: ClaimKind,
    pub mode: ClaimMode,
    pub subjects: Vec<String>,
}

impl Wanted {
    /// An exclusive claim of `kind` on each of `subjects`.
    pub fn exclusive<S: AsRef<str>>(
        kind: ClaimKind,
        subjects: impl IntoIterator<Item = S>,
    ) -> Self {
        Self::of(kind, ClaimMode::Exclusive, subjects)
    }

    /// An exclusive claim of `kind` over its one subject, for a kind that
    /// orders every operation of its sort against the others.
    pub fn sole(kind: ClaimKind) -> Self {
        Self::exclusive(kind, [kind.as_str()])
    }

    pub fn of<S: AsRef<str>>(
        kind: ClaimKind,
        mode: ClaimMode,
        subjects: impl IntoIterator<Item = S>,
    ) -> Self {
        let mut subjects: Vec<String> = (subjects.into_iter())
            .map(|subject| subject.as_ref().to_owned())
            .collect();
        subjects.sort();
        subjects.dedup();
        Self {
            kind,
            mode,
            subjects,
        }
    }
}

/// Takes and releases this daemon run's claims, and wakes the waits for
/// them.
pub struct Claims {
    store: Store,
    signals: Arc<Signals>,
    run: DaemonRun,
    /// Signalled when a take finds a conflicting claim, so a test releases
    /// one only once a caller saw it held.
    #[cfg(any(test, feature = "test-support"))]
    pub refused: tokio::sync::Notify,
}

impl Claims {
    pub fn new(store: Store, signals: Arc<Signals>) -> Self {
        Self {
            store,
            signals,
            run: DaemonRun::new(),
            #[cfg(any(test, feature = "test-support"))]
            refused: tokio::sync::Notify::new(),
        }
    }

    pub fn run(&self) -> &DaemonRun {
        &self.run
    }

    /// Take `wanted` once no conflicting claim holds any of its subjects.
    /// The wait subscribes to the releases before each attempt, so one
    /// released in between still wakes it.
    pub async fn take(&self, wanted: Wanted) -> Result<Claim> {
        let (kind, mut waited) = (wanted.kind, Duration::ZERO);
        let mut released = self.signals.watch_claims();
        loop {
            released.borrow_and_update();
            if let Some(claim) = self.try_take(wanted.clone()).await? {
                count_wait(kind, waited);
                return Ok(claim);
            }
            waited += wait_for_release(&mut released).await;
        }
    }

    /// Take `wanted` when no conflicting claim holds any of its subjects.
    pub async fn try_take(&self, wanted: Wanted) -> Result<Option<Claim>> {
        let (store, run, kind) = (self.store.clone(), self.run.clone(), wanted.kind);
        let release = self.release();
        // In a task of its own, so a caller that stops waiting, such as a
        // request whose client hung up, drops what it took, which releases
        // it, instead of leaving it claimed.
        let taken = tokio::spawn(async move {
            let taken = store.write_unannounced(move |tx| records::take(tx, &run, &wanted));
            anyhow::Ok(taken.await?.map(|id| Claim {
                id,
                kind,
                since: Instant::now(),
                release: Some(release),
            }))
        });
        let taken = taken.await??;
        #[cfg(any(test, feature = "test-support"))]
        if taken.is_none() {
            self.refused.notify_one();
        }
        Ok(taken)
    }

    /// Take `wanted` when no conflicting claim holds any of its subjects,
    /// and run `record` with it in the same transaction, which records
    /// what the claim carries out, such as an operation's step. When
    /// `record` returns `None`, nothing is claimed.
    pub async fn try_take_recorded<T, F>(
        &self,
        wanted: Wanted,
        record: F,
    ) -> Result<Option<(Claim, T)>>
    where
        T: Send + 'static,
        F: FnOnce(&Write<'_>, ClaimId) -> Result<Option<T>> + Send + 'static,
    {
        let (store, run, kind) = (self.store.clone(), self.run.clone(), wanted.kind);
        let release = self.release();
        // In a task of its own, as `try_take` is.
        let taken = tokio::spawn(async move {
            let taken = store.write(move |tx| {
                let Some(id) = records::take(tx, &run, &wanted)? else {
                    return Ok(None);
                };
                match record(tx, id)? {
                    Some(recorded) => Ok(Some((id, recorded))),
                    None => records::release(tx, id).map(|_| None),
                }
            });
            anyhow::Ok(taken.await?.map(|(id, recorded)| {
                let claim = Claim {
                    id,
                    kind,
                    since: Instant::now(),
                    release: Some(release),
                };
                (claim, recorded)
            }))
        });
        taken.await?
    }

    /// Run `operation` in a write transaction once no claim that conflicts
    /// with `wanted` holds any of its subjects, for a decision that fits in
    /// that one transaction and so needs no claim of its own. The
    /// transaction reads the claims, and hands `operation` back when one
    /// holds them, and the wait subscribes to their releases before each
    /// attempt.
    pub async fn write_unclaimed<T, F>(&self, wanted: Wanted, operation: F) -> Result<T>
    where
        T: Send + 'static,
        F: FnOnce(&Write<'_>) -> Result<T> + Send + 'static,
    {
        let (kind, mut waited) = (wanted.kind, Duration::ZERO);
        let (wanted, mut operation) = (Arc::new(wanted), operation);
        let mut released = self.signals.watch_claims();
        loop {
            released.borrow_and_update();
            let unclaimed = wanted.clone();
            let written = (self.store)
                .write(move |tx| match records::conflicts(tx, &unclaimed)? {
                    true => Ok(Err(operation)),
                    false => operation(tx).map(Ok),
                })
                .await?;
            match written {
                Ok(written) => {
                    count_wait(kind, waited);
                    return Ok(written);
                }
                Err(unwritten) => operation = unwritten,
            }
            #[cfg(any(test, feature = "test-support"))]
            self.refused.notify_one();
            waited += wait_for_release(&mut released).await;
        }
    }

    fn release(&self) -> Release {
        Release {
            store: self.store.clone(),
            signals: self.signals.clone(),
        }
    }

    /// Release the claim `id`, which the store records past the request
    /// that took it, as dropping a [`Claim`] does: a release the store
    /// refuses is tried again until it is stored.
    pub async fn release_recorded(&self, id: ClaimId) -> Result<()> {
        match self.release().detach(id) {
            Some(released) => released.await?,
            None => Ok(()),
        }
    }

    /// Claim the items of the spaces `ids`, once nothing else claims them:
    /// their links, item changes, completion and polls, against their
    /// cleanup.
    pub async fn space_items<S: AsRef<str>>(
        &self,
        ids: impl IntoIterator<Item = S>,
    ) -> Result<Claim> {
        self.take(Wanted::exclusive(ClaimKind::SpaceItems, ids))
            .await
    }

    /// Claim the body of the item whose identity is `item` for a rewrite.
    pub async fn item_body(&self, item: &str) -> Result<Claim> {
        self.take(Wanted::exclusive(ClaimKind::ItemBody, [item]))
            .await
    }

    /// [`Self::space_items`] when nothing else claims them.
    pub async fn try_space_items<S: AsRef<str>>(
        &self,
        ids: impl IntoIterator<Item = S>,
    ) -> Result<Option<Claim>> {
        self.try_take(Wanted::exclusive(ClaimKind::SpaceItems, ids))
            .await
    }

    /// Claim the admission of agents to the space `id`: an agent's until
    /// it is tracked, or a conversion's while it is recorded, so no agent
    /// starts in a workspace that becomes a chat.
    pub async fn agent_admission(&self, id: &SpaceId) -> Result<Claim> {
        self.take(Wanted::exclusive(ClaimKind::AgentAdmission, [id]))
            .await
    }

    /// Claim the registry: registering, moving or removing repositories,
    /// or what relies on the registered ones staying where they are.
    pub async fn registry(&self) -> Result<Claim> {
        self.take(Wanted::exclusive(ClaimKind::Registry, [REGISTRY]))
            .await
    }

    /// Claim the resources of the spaces `ids`: a permit hook exclusively,
    /// to exclude lifecycle transitions and other hooks there, and an
    /// operation shared. Fails at once with [`ResourcesBusy`] while a
    /// conflicting claim holds them.
    pub async fn space_resources(
        &self,
        ids: impl IntoIterator<Item = &SpaceId>,
        mode: ClaimMode,
    ) -> Result<Claim> {
        let wanted = Wanted::of(ClaimKind::SpaceResources, mode, ids);
        let claim = self.try_take(wanted).await?;
        claim.ok_or_else(|| ResourcesBusy.into())
    }

    /// Whether a claim that conflicts with `wanted` holds any of its
    /// subjects, read without taking one.
    pub async fn conflicts(&self, wanted: &Wanted) -> Result<bool> {
        let wanted = wanted.clone();
        (self.store)
            .read(move |db| records::conflicts(db, &wanted))
            .await
    }

    /// Whether a claim of `kind` holds `subject`.
    pub async fn is_claimed(&self, kind: ClaimKind, subject: &str) -> Result<bool> {
        let subject = subject.to_owned();
        (self.store)
            .read(move |db| records::held(db, kind, &subject))
            .await
    }

    /// Wait until no claim of `kind` holds `subject`, or return at once when
    /// none does.
    pub async fn released(&self, kind: ClaimKind, subject: &str) -> Result<()> {
        let mut released = self.signals.watch_claims();
        loop {
            released.borrow_and_update();
            if !self.is_claimed(kind, subject).await? {
                return Ok(());
            }
            #[cfg(any(test, feature = "test-support"))]
            self.refused.notify_one();
            // The sender lives as long as the signals this holds.
            let _ = released.changed().await;
        }
    }

    /// Wait until the creation of the workspace `id`, recorded in
    /// `repository_id`, has ended, or return at once when none runs.
    /// Callers must not hold the repository's Git gate: under it, creation
    /// either has yet to record the workspace or already claims it.
    pub async fn wait_for_creation(
        &self,
        gates: &Gates,
        repository_id: &RepositoryId,
        id: &SpaceId,
    ) -> Result<()> {
        drop(gates.lock_git(repository_id).await);
        self.released(ClaimKind::Creation, id.as_str()).await
    }

    /// Release the claims of earlier daemon runs, which a crash or an exit
    /// left behind. Startup does so before it serves requests.
    pub async fn release_earlier_runs(&self) -> Result<()> {
        let run = self.run.clone();
        let wakes = (self.store)
            .write_unannounced(move |tx| records::release_other_runs(tx, &run))
            .await?;
        self.signals.wake(wakes);
        Ok(())
    }
}

/// Wait until a claim is released, returning how long that took.
async fn wait_for_release(released: &mut watch::Receiver<u64>) -> Duration {
    let started = Instant::now();
    // The sender lives as long as the signals that gave the receiver.
    let _ = released.changed().await;
    started.elapsed()
}

/// Count `waited`, the time a caller waited for a claim of `kind` to be
/// released, as a step of its task's unit of work, as a gate's wait counts.
fn count_wait(kind: ClaimKind, waited: Duration) {
    profile::step(Kind::GateWait, waited, || Source::Named(kind.as_str()));
}

/// Refuse, with [`ResourcesBusy`], a lifecycle transition of the space `id`
/// that its own transaction makes while a permit hook there claims its
/// resources.
pub fn require_resources_free(db: &rusqlite::Connection, id: &SpaceId) -> Result<()> {
    match records::held_exclusively(db, ClaimKind::SpaceResources, id.as_str())? {
        true => Err(ResourcesBusy.into()),
        false => Ok(()),
    }
}

/// Another resource operation in the space claims its resources, such as
/// a hook, so one that needs them fails now and may run once it ends.
#[derive(Debug)]
pub struct ResourcesBusy;

impl std::fmt::Display for ResourcesBusy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("space resource operation is in progress; retry when its hook finishes")
    }
}

impl std::error::Error for ResourcesBusy {}

/// A claim this daemon run holds until [`Claim::release`], or until it
/// drops, which releases it in the background.
#[must_use = "a claim is released when it drops"]
pub struct Claim {
    id: ClaimId,
    kind: ClaimKind,
    /// When it was taken, for the hold its release counts.
    since: Instant,
    release: Option<Release>,
}

impl std::fmt::Debug for Claim {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Claim").field(&self.id).finish()
    }
}

/// What releasing a claim needs.
struct Release {
    store: Store,
    signals: Arc<Signals>,
}

impl Release {
    /// Release the claim `id` in a task of its own, queued before this
    /// returns where the store's queue has room, so whatever the caller
    /// writes next finds it released, and waking the waits for it once the
    /// release is stored. A release the store refuses fails the task, and
    /// [`Self::retry`] then releases the claim. A caller that stops waiting
    /// for the task leaves it to finish. None without a runtime, whose wait
    /// nothing needs to wake.
    fn detach(self, id: ClaimId) -> Option<JoinHandle<Result<()>>> {
        let queued = (self.store).try_queue_write_unannounced(move |tx| records::release(tx, id));
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            if queued.is_none() {
                log!("claim {id:?} left for the next daemon run to release");
            }
            return None;
        };
        Some(runtime.spawn(async move {
            let released = match queued {
                Some(queued) => queued.await,
                None => self.release(id).await,
            };
            match released {
                Ok(wakes) => {
                    self.signals.wake(wakes);
                    Ok(())
                }
                Err(error) => {
                    log!("claim {id:?} not released, trying again: {error:#}");
                    tokio::spawn(self.retry(id));
                    Err(error)
                }
            }
        }))
    }

    /// Release the claim `id` until the store stores it, as once a full disk
    /// has room again, and wake the waits for it. A claim this run keeps
    /// holds back what waits for it until the daemon exits. A store that
    /// shuts down leaves it to the next daemon run.
    async fn retry(self, id: ClaimId) {
        let mut delays = Delays::new(release_retries());
        while !self.store.is_shut_down() {
            tokio::time::sleep(delays.take()).await;
            if let Ok(wakes) = self.release(id).await {
                log!("claim {id:?} released");
                self.signals.wake(wakes);
                return;
            }
        }
    }

    async fn release(&self, id: ClaimId) -> Result<crate::signals::Wakes> {
        (self.store)
            .write_unannounced(move |tx| records::release(tx, id))
            .await
    }
}

/// How long a release the store refused waits before it tries again.
fn release_retries() -> ExponentialBuilder {
    ExponentialBuilder::new()
        .with_min_delay(Duration::from_secs(1))
        .with_max_delay(Duration::from_secs(30))
}

impl Claim {
    pub fn id(&self) -> ClaimId {
        self.id
    }

    /// Release the claim, waking the waits for it once the release is
    /// stored.
    pub async fn release(mut self) -> Result<()> {
        let Some(release) = self.release.take() else {
            return Ok(());
        };
        self.count_hold();
        match release.detach(self.id) {
            Some(released) => released.await?,
            None => Ok(()),
        }
    }

    /// Count how long it was held as a step of the unit of work of the task
    /// that releases it, as a gate's hold counts.
    fn count_hold(&self) {
        let kind = self.kind;
        profile::step(Kind::GateHold, self.since.elapsed(), || {
            Source::Named(kind.as_str())
        });
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        if let Some(release) = self.release.take() {
            self.count_hold();
            drop(release.detach(self.id));
        }
    }
}
