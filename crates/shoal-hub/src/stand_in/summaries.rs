use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_ids::space_ids::SpaceId;
use shoal_store::watches::Interest;
use tokio::sync::Notify;

use crate::daemon::{SpaceFacts, Summaries};

pub(super) struct NoFacts;

impl Summaries for NoFacts {
    fn summary_interests(&self) -> Vec<Interest> {
        Vec::new()
    }

    fn tracked_spaces(&self) -> BoxFuture<'_, BTreeSet<SpaceId>> {
        Box::pin(async { BTreeSet::new() })
    }

    fn space_facts<'a>(
        &'a self,
        _: Option<&'a BTreeSet<SpaceId>>,
    ) -> BoxFuture<'a, Result<Vec<SpaceFacts>>> {
        Box::pin(async { Ok(Vec::new()) })
    }
}

pub(super) struct Unreadable(pub String);

impl Summaries for Unreadable {
    fn summary_interests(&self) -> Vec<Interest> {
        Vec::new()
    }

    fn tracked_spaces(&self) -> BoxFuture<'_, BTreeSet<SpaceId>> {
        Box::pin(async { BTreeSet::new() })
    }

    fn space_facts<'a>(
        &'a self,
        _: Option<&'a BTreeSet<SpaceId>>,
    ) -> BoxFuture<'a, Result<Vec<SpaceFacts>>> {
        Box::pin(async { Err(anyhow::anyhow!("{}", self.0)) })
    }
}

/// Facts a test sets, which record each read of them.
#[derive(Default)]
pub(crate) struct Recorded {
    facts: Mutex<BTreeMap<SpaceId, SpaceFacts>>,
    reads: Mutex<Vec<Option<BTreeSet<SpaceId>>>>,
    read: Notify,
    held: Mutex<Option<Arc<Notify>>>,
}

impl Recorded {
    pub(crate) fn put(&self, facts: SpaceFacts) {
        let mut held = self.facts.lock().unwrap();
        held.insert(facts.space.id.clone(), facts);
    }

    pub(crate) fn change(&self, id: &SpaceId, change: impl FnOnce(&mut SpaceFacts)) {
        change(self.facts.lock().unwrap().get_mut(id).unwrap());
    }

    pub(crate) fn remove(&self, id: &SpaceId) {
        self.facts.lock().unwrap().remove(id);
    }

    /// The reads since the last call: the spaces each named, none for
    /// every space.
    pub(crate) fn reads(&self) -> Vec<Option<BTreeSet<SpaceId>>> {
        std::mem::take(&mut self.reads.lock().unwrap())
    }

    /// Wait for the next read.
    pub(crate) fn read(&self) -> tokio::sync::futures::Notified<'_> {
        self.read.notified()
    }

    /// Have each read wait for `released` once it is recorded.
    pub(crate) fn hold(&self, released: Option<Arc<Notify>>) {
        *self.held.lock().unwrap() = released;
    }
}

pub(super) struct Recording(pub Arc<Recorded>);

impl Summaries for Recording {
    fn summary_interests(&self) -> Vec<Interest> {
        vec![Interest::all::<shoal_store::agent_states::AgentStateKind>()]
    }

    fn tracked_spaces(&self) -> BoxFuture<'_, BTreeSet<SpaceId>> {
        Box::pin(async { BTreeSet::new() })
    }

    fn space_facts<'a>(
        &'a self,
        among: Option<&'a BTreeSet<SpaceId>>,
    ) -> BoxFuture<'a, Result<Vec<SpaceFacts>>> {
        Box::pin(async move {
            let recorded = &self.0;
            recorded.reads.lock().unwrap().push(among.cloned());
            recorded.read.notify_waiters();
            let held = recorded.held.lock().unwrap().clone();
            if let Some(released) = held {
                released.notified().await;
            }
            let facts = recorded.facts.lock().unwrap();
            Ok((facts.values())
                .filter(|facts| among.is_none_or(|among| among.contains(&facts.space.id)))
                .cloned()
                .collect())
        })
    }
}
