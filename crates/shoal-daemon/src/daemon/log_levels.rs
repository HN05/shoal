use std::sync::Arc;

use shoal_daemon_base::log::Levels;

use super::Manager;

pub(super) async fn run(manager: Arc<Manager>, levels: Levels) {
    let mut config = manager.config_state.watch();
    loop {
        levels.set(config.borrow_and_update().machine.log);
        if config.changed().await.is_err() {
            return;
        }
    }
}
