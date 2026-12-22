//! No follower of a repository's local config.
use crate::daemon::Followers;

/// Nothing follows a local config's changes.
pub(super) struct NoFollowers;

impl Followers for NoFollowers {
    fn repository_config_changed(&self) {}
}
