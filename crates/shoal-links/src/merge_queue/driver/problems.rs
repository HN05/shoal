//! Tells the user once why a repository's queue stopped, and logs a round
//! that failed, which the next round retries.
use std::{
    collections::HashMap,
    sync::{Mutex, PoisonError},
};

use anyhow::Result;
use shoal_daemon_base::{alerts::About, log};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::{alerts::AlertKind, model::Repository};

use crate::{daemon::Daemon, merge_queue::driver::Drive};

#[derive(Default)]
pub(crate) struct Problems {
    /// Why each repository's queue stopped, as the user was last told.
    stopped: Mutex<HashMap<RepositoryId, String>>,
}

impl Problems {
    pub(crate) async fn report(
        &self,
        daemon: &dyn Daemon,
        repository: &Repository,
        drive: Result<Drive>,
    ) {
        let name = repository.display_name();
        let drive = match drive {
            Ok(drive) => drive,
            Err(error) => return log!("merge queue of {name}: {error:#}"),
        };
        let Some(reason) = self.news(&repository.id, &drive) else {
            return;
        };
        let message = format!("the merge queue of {name} stopped: {reason}");
        let about = About {
            name: None,
            id: None,
            subject: Some(name.to_owned()),
        };
        (daemon.alerts())
            .notify_about(about, AlertKind::MergeQueueStopped, message)
            .await;
    }

    /// Why the queue stopped, unless the user heard that reason last. A
    /// queue that runs or is off forgets it, so a later stop for the same
    /// reason is news again.
    fn news(&self, repository: &RepositoryId, drive: &Drive) -> Option<String> {
        let mut stopped = self.stopped.lock().unwrap_or_else(PoisonError::into_inner);
        let Drive::Stopped(reason) = drive else {
            stopped.remove(repository);
            return None;
        };
        let told = stopped.insert(repository.clone(), reason.clone());
        (told.as_ref() != Some(reason)).then(|| reason.clone())
    }
}

#[cfg(test)]
mod tests;
