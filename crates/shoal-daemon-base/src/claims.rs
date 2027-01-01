use std::sync::Arc;

use anyhow::Result;
use backon::ExponentialBuilder;
use shoal_protocol::profile::{self, Kind, Source};
use shoal_retry::Delays;
use shoal_store::{State, Store, Write};
use tokio::task::JoinHandle;
use tokio::time::{Duration, Instant};

use shoal_ids::space_ids::SpaceId;

use crate::log;
use crate::signals::Signals;
use crate::slow_record;
use takers::{Taker, Takers};

pub mod handovers;
pub mod records;
mod takers;
#[cfg(test)]
mod tests;
mod wait;

pub use shoal_store::claims::{ClaimId, ClaimKind, ClaimMode};

pub const REGISTRY: &str = "registry";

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wanted {
    pub kind: ClaimKind,
    pub mode: ClaimMode,
    pub subjects: Vec<String>,
}

impl Wanted {
    pub fn exclusive<S: AsRef<str>>(
        kind: ClaimKind,
        subjects: impl IntoIterator<Item = S>,
    ) -> Self {
        Self::of(kind, ClaimMode::Exclusive, subjects)
    }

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

pub struct Claims {
    store: Store,
    signals: Arc<Signals>,
    run: DaemonRun,
    takers: Takers,
    #[cfg(any(test, feature = "test-support"))]
    pub refused: tokio::sync::Notify,
    #[cfg(any(test, feature = "test-support"))]
    pub creation_unclaimed: tokio::sync::Notify,
    #[cfg(test)]
    skipped_retry: tokio::sync::Notify,
}

impl Claims {
    pub fn new(store: Store, signals: Arc<Signals>) -> Self {
        Self {
            store,
            signals,
            run: DaemonRun::new(),
            takers: Takers::default(),
            #[cfg(any(test, feature = "test-support"))]
            refused: tokio::sync::Notify::new(),
            #[cfg(any(test, feature = "test-support"))]
            creation_unclaimed: tokio::sync::Notify::new(),
            #[cfg(test)]
            skipped_retry: tokio::sync::Notify::new(),
        }
    }

    pub fn run(&self) -> &DaemonRun {
        &self.run
    }

    pub async fn try_take(&self, wanted: Wanted) -> Result<Option<Claim>> {
        let (store, run, kind) = (self.store.clone(), self.run.clone(), wanted.kind);
        let release = self.release();
        // In a task of its own, so a caller that stops waiting, such as a
        // request whose client hung up, drops what it took, which releases
        // it, instead of leaving it claimed.
        let taken = tokio::spawn(async move {
            let taken = store.write(move |tx| Ok(records::take(tx, &run, &wanted)));
            anyhow::Ok(taken.await?.map(|id| Claim {
                id,
                kind,
                since: Instant::now(),
                release: Some(release),
                taker: None,
            }))
        });
        let taken = taken.await??.map(|claim| self.taken_here(claim));
        #[cfg(any(test, feature = "test-support"))]
        if taken.is_none() {
            self.refused.notify_one();
        }
        Ok(taken)
    }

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
        let taken = tokio::spawn(async move {
            let taken = store.write(move |tx| {
                let Some(id) = records::take(tx, &run, &wanted) else {
                    return Ok(None);
                };
                match record(tx, id)? {
                    Some(recorded) => Ok(Some((id, recorded))),
                    None => {
                        let _ = records::release(tx, id);
                        Ok(None)
                    }
                }
            });
            anyhow::Ok(taken.await?.map(|(id, recorded)| {
                let claim = Claim {
                    id,
                    kind,
                    since: Instant::now(),
                    release: Some(release),
                    taker: None,
                };
                (claim, recorded)
            }))
        });
        let taken = taken.await??;
        Ok(taken.map(|(claim, recorded)| (self.taken_here(claim), recorded)))
    }

    fn taken_here(&self, mut claim: Claim) -> Claim {
        claim.taker = self.takers.add_current(claim.id);
        claim
    }

    fn shown_wait(&self, wanted: &Wanted) -> Option<slow_record::Waiting> {
        let (store, takers, wanted) = (self.store.clone(), self.takers.clone(), wanted.clone());
        slow_record::waits_for(wanted.kind.as_str(), move || {
            takers.of(records::conflicting(&store.state(), &wanted))
        })
    }

    fn release(&self) -> Release {
        Release {
            store: self.store.clone(),
            signals: self.signals.clone(),
        }
    }

    pub async fn release_recorded(&self, id: ClaimId) -> Result<()> {
        match self.release().detach(id) {
            Some(released) => released.await?,
            None => Ok(()),
        }
    }

    pub async fn space_items<S: AsRef<str>>(
        &self,
        ids: impl IntoIterator<Item = S>,
    ) -> Result<Claim> {
        self.take(Wanted::exclusive(ClaimKind::SpaceItems, ids))
            .await
    }

    pub async fn item_body(&self, item: &str) -> Result<Claim> {
        self.take(Wanted::exclusive(ClaimKind::ItemBody, [item]))
            .await
    }

    pub async fn try_space_items<S: AsRef<str>>(
        &self,
        ids: impl IntoIterator<Item = S>,
    ) -> Result<Option<Claim>> {
        self.try_take(Wanted::exclusive(ClaimKind::SpaceItems, ids))
            .await
    }

    pub async fn alert_copies(&self, place: i64) -> Result<Claim> {
        self.take(Wanted::exclusive(
            ClaimKind::AlertCopies,
            [place.to_string()],
        ))
        .await
    }

    pub async fn agent_admission(&self, id: &SpaceId) -> Result<Claim> {
        self.take(Wanted::exclusive(ClaimKind::AgentAdmission, [id]))
            .await
    }

    pub async fn registry(&self) -> Result<Claim> {
        self.take(Wanted::exclusive(ClaimKind::Registry, [REGISTRY]))
            .await
    }

    pub async fn space_resources(
        &self,
        ids: impl IntoIterator<Item = &SpaceId>,
        mode: ClaimMode,
    ) -> Result<Claim> {
        let wanted = Wanted::of(ClaimKind::SpaceResources, mode, ids);
        let claim = self.try_take(wanted).await?;
        claim.ok_or_else(|| ResourcesBusy.into())
    }

    pub async fn conflicts(&self, wanted: &Wanted) -> Result<bool> {
        let wanted = wanted.clone();
        (self.store)
            .read(move |db| Ok(records::conflicts(db.state(), &wanted)))
            .await
    }

    pub async fn is_claimed(&self, kind: ClaimKind, subject: &str) -> Result<bool> {
        let subject = subject.to_owned();
        (self.store)
            .read(move |db| Ok(records::held(db.state(), kind, &subject)))
            .await
    }

    pub async fn released(&self, kind: ClaimKind, subject: &str) -> Result<()> {
        let mut released = self.signals.watch_claims();
        loop {
            released.borrow_and_update();
            if !self.is_claimed(kind, subject).await? {
                return Ok(());
            }
            #[cfg(any(test, feature = "test-support"))]
            self.refused.notify_one();
            let _waiting = self.shown_wait(&Wanted::exclusive(kind, [subject]));
            // The sender lives as long as the signals this holds.
            let _ = released.changed().await;
        }
    }

    pub async fn creating(&self, id: &shoal_ids::worktree_ids::WorktreeId) -> Result<bool> {
        self.is_claimed(ClaimKind::Creation, id.as_str()).await
    }

    /// Wait outside the Git gate, which a seed build the creator needs takes.
    /// Recheck with [`Self::creating`] under the gate before acting.
    pub async fn wait_for_creation(&self, id: &shoal_ids::worktree_ids::WorktreeId) -> Result<()> {
        self.released(ClaimKind::Creation, id.as_str()).await?;
        #[cfg(any(test, feature = "test-support"))]
        self.creation_unclaimed.notify_one();
        Ok(())
    }

    pub async fn release_earlier_runs(&self) -> Result<()> {
        let run = self.run.clone();
        let wakes = (self.store)
            .write(move |tx| Ok(records::release_other_runs(tx, &run)))
            .await?;
        self.signals.wake(wakes);
        Ok(())
    }
}

pub fn require_resources_free(state: &State, id: &SpaceId) -> Result<()> {
    match records::held_exclusively(state, ClaimKind::SpaceResources, id.as_str()) {
        true => Err(ResourcesBusy.into()),
        false => Ok(()),
    }
}

#[derive(Debug)]
pub struct ResourcesBusy;

impl std::fmt::Display for ResourcesBusy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("space resource operation is in progress; retry when its hook finishes")
    }
}

impl std::error::Error for ResourcesBusy {}

#[must_use = "a claim is released when it drops"]
pub struct Claim {
    id: ClaimId,
    kind: ClaimKind,
    since: Instant,
    release: Option<Release>,
    taker: Option<Taker>,
}

impl std::fmt::Debug for Claim {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Claim").field(&self.id).finish()
    }
}

struct Release {
    store: Store,
    signals: Arc<Signals>,
}

impl Release {
    /// Queued before this returns where the store's queue has room, so whatever
    /// the caller writes next finds the claim released.
    fn detach(self, id: ClaimId) -> Option<JoinHandle<Result<()>>> {
        let queued = (self.store).try_queue_write(move |tx| Ok(records::release(tx, id)));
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
            .write(move |tx| Ok(records::release(tx, id)))
            .await
    }
}

fn release_retries() -> ExponentialBuilder {
    ExponentialBuilder::new()
        .with_min_delay(Duration::from_secs(1))
        .with_max_delay(Duration::from_secs(30))
}

impl Claim {
    pub fn id(&self) -> ClaimId {
        self.id
    }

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
