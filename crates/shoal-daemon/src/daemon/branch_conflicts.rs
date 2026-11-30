//! Check the branches of unfinished workspaces against each other as their
//! heads move. See `docs/design/git.md` (Conflicts between spaces).
use shoal_daemon_base::slow_record;
use std::{sync::Arc, time::Duration};

use super::log;
use crate::daemon::Manager;

/// How often the check looks for heads that moved: a commit here, or a push
/// elsewhere that the default branch's sync brought in.
const CHECK_INTERVAL: Duration = Duration::from_secs(30);

pub(super) async fn run(manager: Arc<Manager>) {
    let mut interval = tokio::time::interval(CHECK_INTERVAL);
    loop {
        interval.tick().await;
        let _operation = manager.gates.background_pass().await;
        let checked = manager.spaces.check_conflicts_between_spaces(&*manager);
        if let Err(error) = slow_record::pass("branch conflicts", checked).await {
            log!("conflicts between spaces: {error:#}");
        }
    }
}
