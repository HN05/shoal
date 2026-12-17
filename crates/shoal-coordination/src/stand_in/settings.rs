use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::model::Space;

use super::Recorded;
use crate::{
    config::{Config, Effective, repo::ConfigLayers},
    daemon::Settings,
};

impl Recorded {
    fn layers(&self, repository: Option<&RepositoryId>) -> ConfigLayers {
        let local = self.0.local.lock().unwrap();
        ConfigLayers {
            local_config: (repository.and_then(|id| local.get(id)))
                .cloned()
                .unwrap_or_default(),
            ..ConfigLayers::default()
        }
    }
}

impl Settings for Recorded {
    fn space_settings_in<'a>(
        &'a self,
        id: Option<&'a RepositoryId>,
    ) -> BoxFuture<'a, Result<Effective>> {
        let settings = self.0.config.current().resolve(&self.layers(id));
        Box::pin(async { settings })
    }

    fn space_settings_from<'a>(
        &'a self,
        config: &'a Config,
        space: &'a Space,
        repository: Option<&'a RepositoryId>,
    ) -> BoxFuture<'a, Result<Effective>> {
        let repository = repository.or(space.repository_id());
        let settings = config.resolve(&self.layers(repository));
        Box::pin(async { settings })
    }
}
