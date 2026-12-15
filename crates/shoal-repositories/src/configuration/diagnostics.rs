use std::path::Path;

use shoal_core::config::repo::ConfigLayers;
use shoal_daemon_base::{
    alerts::NewAlert,
    notifications::{About, AlertKind},
};

use crate::Repositories;

impl Repositories {
    pub(super) async fn report_config_diagnostics(
        &self,
        label: &str,
        layers: &ConfigLayers,
        worktree: &Path,
    ) {
        let files = std::iter::once(worktree.to_owned()).chain(layers.local_path.iter().cloned());
        let new = self
            .config
            .new_config_diagnostics(files, &layers.diagnostics);
        for diagnostic in new {
            self.notifications
                .notify_user(NewAlert::shoal(
                    AlertKind::ConfigIgnored,
                    About::named(None),
                    format!("{label}: {}", diagnostic.message()),
                ))
                .await;
        }
    }
}
