//! Answers that follow from two commits and the repository's Git settings,
//! remembered by both, so background passes that ask again start no Git.
use std::{
    collections::HashMap,
    path::Path,
    sync::{LazyLock, Mutex, MutexGuard, PoisonError},
};

use anyhow::Result;
use shoal_refs::CommitId;

use settings::Fingerprint;

mod settings;

const CAPACITY: usize = 4096;

#[derive(Clone, PartialEq, Eq, Hash)]
struct Key {
    settings: Fingerprint,
    first: CommitId,
    second: CommitId,
}

pub(crate) struct CommitAnswers<T>(LazyLock<Mutex<HashMap<Key, T>>>);

impl<T: Clone> CommitAnswers<T> {
    pub(crate) const fn new() -> Self {
        Self(LazyLock::new(Mutex::default))
    }

    /// The answer for `first` and `second` under `repo`'s settings, which
    /// `ask` gives the first time. `ask` reads attributes from a commit, not
    /// from a worktree, whose files the key does not hold.
    pub(crate) async fn get(
        &self,
        repo: &Path,
        first: &CommitId,
        second: &CommitId,
        ask: impl AsyncFnOnce() -> Result<T>,
    ) -> Result<T> {
        let key = Key {
            settings: settings::fingerprint(repo).await?,
            first: first.clone(),
            second: second.clone(),
        };
        self.answer(key, ask).await
    }

    /// A failure is not remembered, so the next call asks again.
    async fn answer(&self, key: Key, ask: impl AsyncFnOnce() -> Result<T>) -> Result<T> {
        if let Some(answer) = self.remembered().get(&key) {
            return Ok(answer.clone());
        }
        let answer = ask().await?;
        let mut remembered = self.remembered();
        if remembered.len() >= CAPACITY {
            remembered.clear();
        }
        remembered.insert(key, answer.clone());
        Ok(answer)
    }

    fn remembered(&self) -> MutexGuard<'_, HashMap<Key, T>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests;
