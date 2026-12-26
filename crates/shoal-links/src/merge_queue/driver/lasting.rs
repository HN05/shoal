//! Tells of each kind of trouble once it has lasted a grace period, and only
//! once until it ends, whatever restarts come between.
use std::{
    collections::HashMap,
    hash::Hash,
    sync::{Mutex, PoisonError},
    time::Instant,
};

use anyhow::Result;
use shoal_daemon_base::conditions::{self, Condition, Ongoing};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_store::Store;

use crate::merge_queue::rank::GRACE;

/// A kind of trouble of a repository's queue.
pub(crate) trait Kind: Eq + Hash + Clone {
    /// What tells it from the other kinds of its condition.
    fn cause(&self) -> String;
}

/// What a round found wrong: each kind of trouble, and what to tell of
/// them all.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Trouble<K> {
    pub kinds: Vec<K>,
    pub message: String,
}

/// What a round met of the kinds of trouble.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Met<K> {
    /// A round that would have met every kind: those it did not have
    /// ended.
    All(Option<Trouble<K>>),
    /// A round that met only this trouble, and tells nothing of the other
    /// kinds.
    Only(Trouble<K>),
    /// A round that tells nothing of any kind.
    Unknown,
}

impl<K> Met<K> {
    /// The kinds that last, when the round ends the others.
    fn lasting(&self) -> Option<&[K]> {
        match self {
            Self::All(trouble) => Some(trouble.as_ref().map_or(&[], |trouble| &trouble.kinds)),
            Self::Only(_) | Self::Unknown => None,
        }
    }
}

/// The trouble of one condition, such as a queue that keeps failing. The
/// store keeps which of its kinds the user heard of.
pub(crate) struct Lasting<K> {
    condition: Condition,
    /// When each repository's kinds of trouble that have not ended began.
    since: Mutex<HashMap<RepositoryId, HashMap<K, Instant>>>,
}

/// A message for the user, and the kinds it tells of.
pub(crate) struct News {
    pub message: String,
    pub heard: Heard,
}

/// The kinds the user hears of in [`News`], to record once it is told.
pub(crate) struct Heard(Vec<Ongoing>);

impl Heard {
    pub(crate) async fn record(self, store: &Store) -> Result<()> {
        (store.write(move |tx| {
            for ongoing in &self.0 {
                ongoing.tell(tx, &[SpaceId::root()]);
            }
            Ok(())
        }))
        .await
    }
}

impl<K: Kind> Lasting<K> {
    pub(crate) fn new(condition: Condition) -> Self {
        Self {
            condition,
            since: Mutex::default(),
        }
    }

    /// What to tell the user of the trouble a round `met` at `now`, once one
    /// of its kinds that they have not heard of has lasted a grace period.
    /// A round that ends a kind makes its return news.
    pub(crate) async fn news(
        &self,
        store: &Store,
        repository: &RepositoryId,
        met: Met<K>,
        now: Instant,
    ) -> Result<Option<News>> {
        self.end_others(store, repository, &met).await?;
        let Some((trouble, lasted)) = self.track(repository, met, now) else {
            return Ok(None);
        };
        let state = store.state();
        if (lasted.iter()).all(|kind| !self.ongoing(repository, kind).is_new(&state)) {
            return Ok(None);
        }
        Ok(Some(News {
            heard: Heard(
                trouble
                    .kinds
                    .iter()
                    .map(|kind| self.ongoing(repository, kind))
                    .collect(),
            ),
            message: trouble.message,
        }))
    }

    /// Keep when each kind of trouble a round `met` at `now` began, and end
    /// those it ends, telling the user nothing.
    pub(crate) async fn note(
        &self,
        store: &Store,
        repository: &RepositoryId,
        met: Met<K>,
        now: Instant,
    ) -> Result<()> {
        self.end_others(store, repository, &met).await?;
        self.track(repository, met, now);
        Ok(())
    }

    fn ongoing(&self, repository: &RepositoryId, kind: &K) -> Ongoing {
        Ongoing::of(self.condition, repository.as_str(), kind.cause())
    }

    /// Forget that the user heard of the kinds a round that `met` them ends.
    async fn end_others(
        &self,
        store: &Store,
        repository: &RepositoryId,
        met: &Met<K>,
    ) -> Result<()> {
        let Some(lasting) = met.lasting() else {
            return Ok(());
        };
        let lasting: Vec<Ongoing> = (lasting.iter())
            .map(|kind| self.ongoing(repository, kind))
            .collect();
        conditions::end_others(store, self.condition, repository.as_str(), &lasting).await
    }

    /// Keep when each kind of the trouble `met` at `now` began; the trouble,
    /// with those of its kinds that have lasted a grace period.
    fn track(
        &self,
        repository: &RepositoryId,
        met: Met<K>,
        now: Instant,
    ) -> Option<(Trouble<K>, Vec<K>)> {
        let mut since = self.since.lock().unwrap_or_else(PoisonError::into_inner);
        let (trouble, all) = match met {
            Met::All(None) => {
                since.remove(repository);
                return None;
            }
            Met::Unknown => return None,
            Met::All(Some(trouble)) => (trouble, true),
            Met::Only(trouble) => (trouble, false),
        };
        let since = since.entry(repository.clone()).or_default();
        if all {
            since.retain(|kind, _| trouble.kinds.contains(kind));
        }
        for kind in &trouble.kinds {
            since.entry(kind.clone()).or_insert(now);
        }
        let lasted = (trouble.kinds.iter())
            .filter(|kind| now.saturating_duration_since(since[*kind]) >= GRACE)
            .cloned()
            .collect();
        Some((trouble, lasted))
    }
}

#[cfg(test)]
mod tests;
