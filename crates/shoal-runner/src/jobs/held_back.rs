//! The waiting jobs the forge lists for this machine's labels that its
//! runner does not run: those in a workspace's containers, where it runs
//! none. The runner leaves them to other runners and tells the user why.
use anyhow::Result;
use shoal_daemon_base::{
    alerts::{About, NewAlert},
    containers::JobRuntime,
};
use shoal_forge_types::{ForgeRepo, ci::runner::WaitingJob};
use shoal_protocol::{
    alerts::AlertKind,
    model::{Repository, RunnerLabels},
};

use super::{
    backend::{NoWorkspaceContainers, workspace_containers},
    lock,
    reports::takes_as_matched,
};
use crate::Runner;

impl Runner {
    /// Pass over each job of `waiting` on `forge` that the runner, which
    /// takes jobs on `labels` beside `runtime`, does not run, and tell the
    /// user why. Returns the jobs it runs.
    pub(super) async fn hold_back_jobs(
        &self,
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
            self.tell_held_back(repository, &held[0], refusal).await;
        }
        Ok(taken)
    }

    /// Tell the user that this machine's runner left `job` to other runners
    /// for `refusal`, unless it told them of that reason before.
    async fn tell_held_back(
        &self,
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
        let alert = NewAlert::shoal(AlertKind::RunnerFailed, About::default(), message);
        self.notifications.notify_user(alert).await;
    }
}
