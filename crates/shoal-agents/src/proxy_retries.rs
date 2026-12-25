use anyhow::Result;
use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::space_names::SpaceSelector;

use crate::Agents;
use crate::daemon::Daemon;
pub use shoal_protocol::executions::ProxyRetry;

impl Agents {
    /// Kept only in memory: the proxy lives and dies with the wrapper, so a
    /// restart that forgets its retry loses nothing that still runs.
    pub async fn report_proxy_retry(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        execution: ExecutionId,
        retry: Option<ProxyRetry>,
    ) -> Result<()> {
        daemon.spaces().select_space_id(selector).await?;
        let mut retries = self.proxy_retries.lock().unwrap();
        match retry {
            Some(retry) => retries.insert(execution, retry),
            None => retries.remove(&execution),
        };
        Ok(())
    }

    /// `None`, once the upstream answers again, forgets the reset, so a later
    /// failure backs off as its own.
    pub async fn report_upstream_reset(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        execution: ExecutionId,
        resets_at: Option<crate::time::UnixTime>,
    ) -> Result<()> {
        daemon.spaces().select_space_id(selector).await?;
        self.record_upstream_reset(daemon, execution, resets_at)
            .await
    }

    /// A wrapper that only lost its connection may come back with its proxy,
    /// and the reset still holds for it.
    pub async fn forget_proxy_reports(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        execution: &ExecutionId,
        ended: bool,
    ) {
        self.proxy_retries.lock().unwrap().remove(execution);
        self.forget_upstream_limit(execution, "its wrapper is gone");
        if !ended {
            return;
        }
        let forgot = self
            .record_upstream_reset(daemon, execution.to_owned(), None)
            .await;
        if let Err(error) = forgot {
            crate::log!("forget the upstream reset of an ended execution: {error:#}");
        }
    }

    pub fn proxy_retry(&self, executions: &[crate::model::Execution]) -> Option<ProxyRetry> {
        let retries = self.proxy_retries.lock().unwrap();
        executions
            .iter()
            .find_map(|execution| retries.get(&execution.id))
            .cloned()
    }
}
