use anyhow::Result;
use shoal_daemon_base::{
    alerts::{About, AlertKind, NewAlert},
    conditions::{self, Condition, Ongoing},
};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::model::Repository;

use crate::{Runner, daemon::Daemon};

impl Runner {
    /// Tell this machine's owner and the agents running on it that its
    /// runner failed, as `message` says.
    pub(super) async fn tell_runner_failed(&self, daemon: &dyn Daemon, message: String) {
        let alert = NewAlert::shoal(AlertKind::RunnerFailed, About::default(), message);
        self.notifications
            .notify(daemon.coordinators(), alert)
            .await;
    }

    /// [`Self::tell_runner_failed`] of a failure the owner ends by `step`,
    /// which their copy alone says.
    pub(super) async fn tell_runner_needs(
        &self,
        daemon: &dyn Daemon,
        message: String,
        step: impl Into<String>,
    ) {
        let alert = NewAlert::shoal(AlertKind::RunnerFailed, About::default(), message);
        self.notifications
            .notify(daemon.coordinators(), alert.for_owner(step))
            .await;
    }

    /// Tell them that the runner of `repository` could not be registered or
    /// deleted, once per failure until [`Self::runner_changed`].
    pub(super) async fn tell_runner_unchanged(
        &self,
        daemon: &dyn Daemon,
        repository: &Repository,
        error: &anyhow::Error,
    ) {
        let message = format!(
            "The runner of {} could not change",
            repository.display_name()
        );
        // The error may name what to install or configure.
        let reason = format!("The reason: {error:#}");
        let failure = format!("{error:#}");
        let ongoing = Ongoing::of(Condition::RunnerUnchanged, repository.id.as_str(), failure);
        let alert = NewAlert::shoal(AlertKind::RunnerFailed, About::default(), message)
            .for_owner(reason)
            .while_ongoing(ongoing);
        (self.notifications)
            .notify(daemon.coordinators(), alert)
            .await;
    }

    pub(super) async fn runner_changed(&self, repository: &RepositoryId) -> Result<()> {
        let condition = Condition::RunnerUnchanged;
        conditions::end_others(&self.store, condition, repository.as_str(), &[]).await
    }
}
