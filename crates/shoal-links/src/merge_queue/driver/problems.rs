//! Tells the user once why a repository's queue stopped, and logs a round
//! that failed, which the next round retries.
use std::{
    collections::HashMap,
    sync::{Mutex, PoisonError},
    time::Instant,
};

use anyhow::Result;
use shoal_daemon_base::{alerts::About, log};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::{alerts::AlertKind, model::Repository};
use shoal_store::Store;

use super::lasting::{Kind, Lasting, Met};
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
        tell(daemon, repository, message).await;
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

/// Tells the user of the trouble of `lasting` that a round of the queue of
/// `repository` `met` at `now`, once it is news.
pub(super) async fn tell_lasting<K: Kind>(
    (daemon, store): (&dyn Daemon, &Store),
    repository: &Repository,
    lasting: &Lasting<K>,
    met: Met<K>,
    now: Instant,
) {
    let name = repository.display_name();
    let news = match lasting.news(store, &repository.id, met, now).await {
        Ok(Some(news)) => news,
        Ok(None) => return,
        Err(error) => return log!("merge queue of {name}: {error:#}"),
    };
    tell(daemon, repository, news.message).await;
    // Recorded after the alert, so a crash between repeats it rather than
    // losing it.
    if let Err(error) = news.heard.record(store).await {
        log!("merge queue of {name}: {error:#}");
    }
}

/// Tells the user `message` about the queue of `repository`.
pub(super) async fn tell(daemon: &dyn Daemon, repository: &Repository, message: String) {
    let about = About {
        name: None,
        id: None,
        subject: Some(repository.display_name().to_owned()),
    };
    (daemon.alerts())
        .notify_about(about, AlertKind::MergeQueueStopped, message)
        .await;
}

#[cfg(test)]
mod tests;
