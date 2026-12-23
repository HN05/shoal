//! The layers and settings of each repository's checkout, kept while the
//! files behind them and the global config stay as they were. The daemon's
//! passes read every repository's settings many times a minute, and parsing
//! and resolving them takes far longer than reading their files.
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use shoal_core::config::{Config, Effective, repo::Contents};
use shoal_ids::repository_ids::RepositoryId;

use super::resolution::LoadedLayers;

pub(super) struct Kept {
    /// Held, so no later config takes its address.
    config: Arc<Config>,
    contents: Contents,
    pub layers: LoadedLayers,
    pub settings: Effective,
}

impl Kept {
    pub fn new(
        config: Arc<Config>,
        contents: Contents,
        layers: LoadedLayers,
        settings: Effective,
    ) -> Self {
        Self {
            config,
            contents,
            layers,
            settings,
        }
    }

    fn holds(&self, config: &Arc<Config>, contents: &Contents) -> bool {
        Arc::ptr_eq(&self.config, config) && self.contents == *contents
    }
}

#[derive(Default)]
pub(crate) struct KeptSettings(Mutex<HashMap<RepositoryId, Arc<Kept>>>);

impl KeptSettings {
    pub(super) fn get(
        &self,
        repository: &RepositoryId,
        config: &Arc<Config>,
        contents: &Contents,
    ) -> Option<Arc<Kept>> {
        let kept = self.0.lock().unwrap().get(repository)?.clone();
        kept.holds(config, contents).then_some(kept)
    }

    /// Keep `kept` for `repository`, and nothing for a repository that
    /// `registered` denies.
    pub(super) fn keep(
        &self,
        repository: RepositoryId,
        kept: Arc<Kept>,
        registered: impl Fn(&RepositoryId) -> bool,
    ) {
        let mut all = self.0.lock().unwrap();
        all.insert(repository, kept);
        all.retain(|id, _| registered(id));
    }
}
