use anyhow::Result;
use shoal_protocol::config::answers::ReloadReport;

use crate::daemon::Manager;

pub(super) async fn reload(manager: &Manager) -> Result<ReloadReport> {
    manager.reload_config_and_recheck().await?;
    Ok(ReloadReport {
        diagnostics: manager
            .config()
            .diagnostics
            .iter()
            .map(|diagnostic| diagnostic.message())
            .collect(),
    })
}
