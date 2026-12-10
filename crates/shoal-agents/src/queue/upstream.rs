//! The queued agents an upstream limit holds, read from what each would
//! send its requests as: its tool, model and proxy.
use std::collections::HashMap;

use anyhow::Result;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::agent::ModelChoice;

use super::store::{QueuedRow, queued_rows};
use crate::Agents;
use crate::config::Effective;
use crate::daemon::Daemon;
use crate::model::HeldBy;
use crate::state::QueueKind;
use crate::time::UnixTime;
use crate::upstream_limits::QueuedSender;
use shoal_store::State;

impl Agents {
    /// The agents of `queued` that an upstream limit standing now holds,
    /// with the hold each waits for.
    pub(super) async fn upstream_limited(
        &self,
        daemon: &dyn Daemon,
        queued: &[QueuedRow],
    ) -> Result<HashMap<QueueEntryId, HeldBy>> {
        let now = UnixTime::now();
        if queued.is_empty() || !self.upstream_limit_stands(now) {
            return Ok(HashMap::new());
        }
        let senders = self.queued_senders(daemon, queued).await?;
        Ok(self.upstream_holds(senders, now))
    }

    /// What each queued agent would send its requests as, in the order the
    /// queue would start them.
    pub(crate) async fn ranked_senders(&self, daemon: &dyn Daemon) -> Result<Vec<QueuedSender>> {
        let records = self.records.clone();
        let queued = (self.store)
            .read(move |db| queued_rows(db, &*records))
            .await?;
        let mut senders = self.queued_senders(daemon, &queued).await?;
        let order: HashMap<QueueEntryId, usize> = (self.ranked_queue(daemon).await?.into_iter())
            .enumerate()
            .map(|(index, ranked)| (ranked.id, index))
            .collect();
        senders.sort_by_key(|sender| order.get(&sender.entry).copied().unwrap_or(usize::MAX));
        Ok(senders)
    }

    /// What each agent of `queued` would send its requests as: its tool's
    /// route and its model, a restore's as its agent ran, else as its
    /// settings resolve the launch's. An agent whose settings do not
    /// resolve is left out.
    async fn queued_senders(
        &self,
        daemon: &dyn Daemon,
        queued: &[QueuedRow],
    ) -> Result<Vec<QueuedSender>> {
        let agents: Vec<_> = (queued.iter())
            .filter(|row| row.kind != QueueKind::Job)
            .collect();
        let ran = self.restored_models(&agents).await?;
        let mut read = HashMap::new();
        let mut senders = Vec::new();
        for row in agents {
            let Some(settings) = self.entry_settings(daemon, &mut read, row).await else {
                continue;
            };
            senders.push(sender(row, settings, requested_model(row, &ran)));
        }
        Ok(senders)
    }

    /// The model each restore of `agents` ran its agent with, by its
    /// execution, for those whose record names one.
    async fn restored_models(&self, agents: &[&QueuedRow]) -> Result<HashMap<ExecutionId, String>> {
        let restored: Vec<_> = (agents.iter())
            .filter(|row| row.kind == QueueKind::Restore)
            .filter_map(|row| row.execution.clone())
            .collect();
        (self.store)
            .read(move |db| Ok(models_run(db.state(), &restored)))
            .await
    }

    /// The settings of `row`'s repository, or the global ones without one,
    /// read once into `cache`; none when they do not resolve.
    async fn entry_settings<'a>(
        &self,
        daemon: &dyn Daemon,
        cache: &'a mut HashMap<Option<RepositoryId>, Option<Effective>>,
        row: &QueuedRow,
    ) -> Option<&'a Effective> {
        if !cache.contains_key(&row.repository) {
            let settings = self.settings_of(daemon, row.repository.as_ref()).await;
            cache.insert(row.repository.clone(), settings.ok());
        }
        cache.get(&row.repository)?.as_ref()
    }
}

/// The model `row` asks for over its configured one: a restore's, the one
/// its agent ran with as `ran` holds it, and a launch's, its own.
fn requested_model(row: &QueuedRow, ran: &HashMap<ExecutionId, String>) -> ModelChoice {
    let model = match row.kind {
        QueueKind::Restore => (row.execution.as_ref()).and_then(|id| ran.get(id).cloned()),
        QueueKind::Launch | QueueKind::Job | QueueKind::Command | QueueKind::SeedBuild => {
            row.model.clone()
        }
    };
    ModelChoice {
        model,
        effort: None,
    }
}

/// What `row` would send its requests as under `settings`, asking for
/// `requested`.
fn sender(row: &QueuedRow, settings: &Effective, requested: ModelChoice) -> QueuedSender {
    QueuedSender {
        entry: row.id.clone(),
        execution: row.execution.clone(),
        model: shoal_core::agents::resolve_model(settings, &row.agent, requested).model,
        route: settings.proxy_route(&row.agent),
        key: settings.proxy_key(&row.agent).cloned(),
        tool: row.agent.clone(),
    }
}

/// The model each of `executions` ran with, of those whose record names
/// one.
fn models_run(state: &State, executions: &[ExecutionId]) -> HashMap<ExecutionId, String> {
    let mut models = HashMap::new();
    for id in executions {
        let record = crate::executions::records::get(state, id);
        if let Some(model) = record.and_then(|record| record.model) {
            models.insert(id.clone(), model);
        }
    }
    models
}

#[cfg(test)]
mod tests;
