use crate::daemon::Followers;

pub(super) struct NoFollowers;

impl Followers for NoFollowers {
    fn repository_config_changed(&self) {}
}
