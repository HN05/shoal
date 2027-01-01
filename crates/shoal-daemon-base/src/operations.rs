mod entry;
mod recorded;
mod reserved;
mod scopes;
pub mod supervision;
mod worker;

pub use entry::Entry;
pub use recorded::{
    MergeRecords, MoveRecords, MoveWorker, PreparationRecords, PullOpeningRecords, PushRecords,
    Recorded, Records, RevertRecords, UnmergeRecords,
};
pub use scopes::WorkerRequest;

use shoal_ids::space_ids::SpaceId;
use shoal_protocol::scope_tokens::ScopeToken;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use anyhow::Result;
use shoal_protocol::paths::Paths;
use shoal_store::Store;
use uuid::Uuid;

use crate::gates::Gates;
use crate::protocol::operations::{Ended, OperationKind, Order};
#[cfg(any(test, feature = "test-support"))]
pub use worker::fake;

const ENDED_KEPT_FOR: Duration = Duration::from_secs(600);

pub struct Operations {
    paths: Paths,
    gates: Arc<Gates>,
    store: Store,
    records: Records,
    entries: Mutex<HashMap<String, Arc<Entry>>>,
    scopes: Mutex<HashMap<ScopeToken, scopes::Scope>>,
    #[cfg(any(test, feature = "test-support"))]
    faked: std::sync::atomic::AtomicBool,
    #[cfg(any(test, feature = "test-support"))]
    fail_next_start: std::sync::atomic::AtomicBool,
}

impl Operations {
    pub fn new(paths: Paths, gates: Arc<Gates>, store: Store, records: Records) -> Self {
        Self {
            paths,
            gates,
            store,
            records,
            entries: Mutex::default(),
            scopes: Mutex::default(),
            #[cfg(any(test, feature = "test-support"))]
            faked: Default::default(),
            #[cfg(any(test, feature = "test-support"))]
            fail_next_start: Default::default(),
        }
    }

    pub fn paths(&self) -> &Paths {
        &self.paths
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn fake_workers(&self) {
        self.faked.store(true, std::sync::atomic::Ordering::Relaxed);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub async fn start_unrecorded(
        self: &Arc<Self>,
        workspace: SpaceId,
        spec: crate::protocol::operations::OperationSpec,
        caller: &crate::callers::Caller,
    ) -> Result<String> {
        let reserved = self.reserve(workspace, spec.kind(), caller);
        reserved.start(spec, None).await
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn fail_next_start(&self) {
        assert!(self.fakes());
        self.fail_next_start
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }

    pub fn fakes(&self) -> bool {
        #[cfg(any(test, feature = "test-support"))]
        return self.faked.load(std::sync::atomic::Ordering::Relaxed);
        #[cfg(not(any(test, feature = "test-support")))]
        false
    }

    fn start_worker(
        &self,
        order: &Order,
        env: Option<BTreeMap<String, String>>,
        token: Option<&ScopeToken>,
    ) -> Result<worker::Worker> {
        #[cfg(any(test, feature = "test-support"))]
        if self.fakes() {
            if self
                .fail_next_start
                .swap(false, std::sync::atomic::Ordering::Relaxed)
            {
                anyhow::bail!("fake worker failed to start");
            }
            return Ok(fake::start(order, env, token));
        }
        worker::spawn(&self.paths, order, env, token)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn running_for_test(&self, workspace: SpaceId, kind: OperationKind) -> String {
        self.register(workspace, kind, None).0
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn supervised_for_test(&self, workspace: SpaceId, kind: OperationKind) -> String {
        let (id, entry) = self.register(workspace, kind, None);
        entry.supervise(supervision::run::Run::first(crate::claims::ClaimId::new(1)));
        id
    }

    pub fn runs_in(&self, id: &SpaceId) -> bool {
        (self.running().iter()).any(|entry| &entry.workspace == id)
    }

    pub fn over(&self, id: &str) -> bool {
        (self.get(id)).is_none_or(|entry| entry.events_from(u64::MAX).1.is_some())
    }

    pub fn ending_of(&self, id: &str) -> Option<Option<Ended>> {
        self.get(id).map(|entry| entry.ending())
    }

    pub async fn ended(&self, id: &str) -> Option<Ended> {
        let entry = self.get(id)?;
        let mut changed = entry.watch();
        loop {
            if let (_, Some(ended)) = entry.events_from(u64::MAX) {
                return Some(ended);
            }
            changed.changed().await.ok()?;
        }
    }

    fn register(
        &self,
        workspace: SpaceId,
        kind: OperationKind,
        starter: Option<SpaceId>,
    ) -> (String, Arc<Entry>) {
        let id = Uuid::new_v4().to_string();
        let entry = Arc::new(Entry::new(workspace, kind, starter));
        let mut entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        entries.insert(id.clone(), entry.clone());
        (id, entry)
    }

    pub fn get(&self, id: &str) -> Option<Arc<Entry>> {
        let entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        entries.get(id).cloned()
    }

    pub fn runs(&self, id: &str) -> bool {
        self.get(id).is_some_and(|entry| entry.running())
    }

    pub fn working_in(&self) -> HashSet<SpaceId> {
        let entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        (entries.values())
            .filter(|entry| entry.running())
            .map(|entry| entry.workspace.clone())
            .collect()
    }

    pub fn running(&self) -> Vec<Arc<Entry>> {
        let entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        entries
            .values()
            .filter(|entry| entry.running())
            .cloned()
            .collect()
    }

    fn forget(&self, id: &str) {
        let mut entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        entries.remove(id);
    }

    async fn expire(&self, id: &str) {
        tokio::time::sleep(ENDED_KEPT_FOR).await;
        self.forget(id);
    }
}

#[cfg(test)]
mod tests;
