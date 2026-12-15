use std::path::Path;

use shoal_core::config::{recovery::Diagnostic, repo::ConfigLayers};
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
        parsed: &[Diagnostic],
    ) {
        let directories = std::iter::once(worktree.to_owned()).chain(
            layers
                .local_path
                .iter()
                .filter_map(|path| path.parent().map(Path::to_owned)),
        );
        let mut new = self.config.new_file_diagnostics(directories, parsed);
        let contextual: Vec<_> = layers
            .diagnostics
            .iter()
            .filter(|diagnostic| !parsed.contains(diagnostic))
            .cloned()
            .collect();
        let files = std::iter::once(worktree.to_owned()).chain(layers.local_path.iter().cloned());
        new.extend(self.config.new_config_diagnostics(files, &contextual));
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
