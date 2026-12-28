use anyhow::Result;
use shoal_daemon_base::containers::{JobRuntime, NoWorkspaceContainers, workspace_containers};
use shoal_forge_types::{ForgeRepo, ci::runner::WaitingJob};
use shoal_protocol::model::{Repository, RunnerLabels};

use super::{lock, reports::takes_as_matched};
use crate::{Runner, daemon::Daemon};

impl Runner {
    pub(super) async fn hold_back_jobs(
        &self,
        daemon: &dyn Daemon,
        (repository, forge): (&Repository, &ForgeRepo),
        (labels, runtime): (&RunnerLabels, Option<&JobRuntime>),
        waiting: Vec<WaitingJob>,
    ) -> Result<Vec<WaitingJob>> {
        let (taken, held): (Vec<_>, Vec<_>) =
            (waiting.into_iter()).partition(|job| takes_as_matched(forge, labels, &job.labels));
        if held.is_empty() {
            return Ok(taken);
        }
        let (id, handles) = (
            repository.id.clone(),
            held.iter().map(|job| job.handle.clone()),
        );
        let handles: Vec<String> = handles.collect();
        self.store
            .write(move |tx| {
                for handle in &handles {
                    super::passed_over::pass(tx, &id, handle);
                }
                Ok(())
            })
            .await?;
        if let Err(refusal) = workspace_containers(std::env::consts::OS, runtime) {
            self.tell_held_back(daemon, repository, &held[0], refusal)
                .await;
        }
        Ok(taken)
    }

    /// Tells each reason once.
    async fn tell_held_back(
        &self,
        daemon: &dyn Daemon,
        repository: &Repository,
        job: &WaitingJob,
        refusal: NoWorkspaceContainers,
    ) {
        if lock(&self.jobs.held_back_told).replace(refusal) == Some(refusal) {
            return;
        }
        let message = format!(
            "This machine runs no CI job that asks for `[shoal, docker]`, such as {} of {}: \
             {refusal}. It leaves them to other runners.",
            job.name,
            repository.display_name()
        );
        match refusal.owner_step() {
            Some(step) => self.tell_runner_needs(daemon, message, step).await,
            None => self.tell_runner_failed(daemon, message).await,
        }
    }
}
