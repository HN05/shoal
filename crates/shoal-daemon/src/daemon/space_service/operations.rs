//! How the spaces check an operation's target and answer its failure.
use shoal_protocol::protocol::{Body, Operation};

use crate::daemon::Manager;
use shoal_daemon_base::callers::reach::Need;
use shoal_spaces::target_checks::TargetCheck;

impl shoal_spaces::daemon::Operations for Manager {
    fn target_check(&self, operation: &Operation) -> Option<TargetCheck> {
        crate::daemon::target_checks::Checked::target_check(operation)
    }

    fn need(&self, operation: &Operation) -> Need {
        crate::daemon::scope::Scoped::need(operation)
    }

    fn failure(&self, error: &anyhow::Error) -> Body {
        crate::daemon::answer::failure(error)
    }
}
