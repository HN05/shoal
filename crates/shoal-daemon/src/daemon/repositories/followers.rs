//! Those who follow a repository's local config.
use shoal_repositories::daemon::Followers;

use crate::daemon::Manager;

impl Followers for Manager {
    fn repository_config_changed(&self) {
        // The runner follows `runner.enabled` as soon as it changes.
        self.runner.jobs().settings_changed();
        self.hub.shared_repository_configs_changed();
    }
}
