use std::{sync::Arc, time::Duration};

use super::log;
use crate::daemon::Manager;

const CHECK_INTERVAL: Duration = Duration::from_secs(30);

pub(super) async fn run(manager: Arc<Manager>) {
    let mut interval = tokio::time::interval(CHECK_INTERVAL);
    loop {
        interval.tick().await;
        let _operation = manager.gates.background_pass().await;
        let checked = manager.spaces.check_conflicts_between_spaces(&*manager);
        if let Err(error) = manager.slow_record.pass("branch conflicts", checked).await {
            log!("conflicts between spaces: {error:#}");
        }
    }
}
