use std::sync::Arc;

use futures_util::{FutureExt as _, future::BoxFuture};
use shoal_core::config::Shared;
use shoal_daemon_base::notifications::About;
use shoal_protocol::{
    alerts::AlertKind,
    hub::{
        shared_config::FileName,
        sharing::{Copies, Edits},
    },
};

use super::values::SharedValue;
use crate::{
    Hub,
    daemon::Daemon,
    log,
    sharing::{Agreed, Copy, Edit, Items, Kind, Sharing},
};

mod local;

pub(crate) struct SharedFiles;

#[derive(Default)]
pub(crate) struct Files {
    sharing: Sharing,
}

impl Kind for SharedFiles {
    type Key = FileName;
    type Value = String;

    const NAME: &'static str = "file";

    fn stored(value: &String) -> SharedValue {
        SharedValue::Text(value.clone())
    }

    fn from_stored(stored: SharedValue) -> anyhow::Result<String> {
        match stored {
            SharedValue::Text(text) => Ok(text),
            SharedValue::Repository { .. } => {
                anyhow::bail!("a shared {} holds a repository", Self::NAME)
            }
        }
    }

    fn sharing(hub: &Hub) -> &Sharing {
        &hub.shared_files.sharing
    }

    fn stored_key(text: &str) -> anyhow::Result<FileName> {
        text.parse()
    }

    fn edits(edits: Vec<Edit<Self>>) -> Edits {
        Edits::Files(edits)
    }

    fn copies(copies: Vec<Copy<Self>>) -> Copies {
        Copies::Files(copies)
    }

    fn of(copies: Copies) -> Option<Vec<Copy<Self>>> {
        match copies {
            Copies::Files(copies) => Some(copies),
            Copies::Repositories(_) | Copies::RepositoryConfigs(_) => None,
        }
    }

    fn items<'a>(
        hub: &'a Hub,
        _: &'a dyn Daemon,
        _: &'a Agreed<Self>,
    ) -> BoxFuture<'a, anyhow::Result<Items<Self>>> {
        let paths = hub.paths.clone();
        async move { tokio::task::spawn_blocking(move || Shared::files(&paths)).await? }.boxed()
    }

    fn sendable<'a>(
        _: &'a Hub,
        _: &'a dyn Daemon,
        edits: Vec<Edit<Self>>,
    ) -> BoxFuture<'a, Vec<Edit<Self>>> {
        futures_util::future::ready(edits).boxed()
    }

    fn take<'a>(
        hub: &'a Arc<Hub>,
        daemon: &'a Arc<dyn Daemon>,
        _: &'a shoal_protocol::hub::PublicKey,
        copies: Vec<Copy<Self>>,
        agreed: &'a Agreed<Self>,
        sent: &'a [Edit<Self>],
    ) -> BoxFuture<'a, anyhow::Result<Vec<Copy<Self>>>> {
        hub.take_file_copies(&**daemon, copies, agreed, sent)
            .boxed()
    }
}

impl Hub {
    async fn take_file_copies(
        &self,
        daemon: &dyn Daemon,
        copies: Vec<Copy<SharedFiles>>,
        agreed: &Agreed<SharedFiles>,
        sent: &[Edit<SharedFiles>],
    ) -> anyhow::Result<Vec<Copy<SharedFiles>>> {
        let paths = self.paths.clone();
        let (agreed, sent) = (agreed.clone(), sent.to_vec());
        let taken = move || local::take(&paths, copies, &agreed, &sent);
        let taken = tokio::task::spawn_blocking(taken).await??;
        if taken.wrote {
            self.reload_shared(daemon).await;
        }
        if !taken.kept.is_empty() {
            self.tell_kept(daemon, &taken.kept).await;
        }
        Ok(taken.agreed)
    }

    async fn reload_shared(&self, daemon: &dyn Daemon) {
        if let Err(error) = daemon.global_config().reload_config().await {
            let message = format!(
                "Shoal could not apply the shared files from the hub: {error:#}. Check the named file and run shoal config reload"
            );
            log!("hub: {message}");
            (self.notify(
                daemon,
                About::named(None),
                AlertKind::EnvironmentProblem,
                message,
            ))
            .await;
        }
    }

    async fn tell_kept(&self, daemon: &dyn Daemon, kept: &[std::path::PathBuf]) {
        let kept: Vec<String> = (kept.iter())
            .map(|path| path.display().to_string())
            .collect();
        let message = format!(
            "The hub's copy of the shared config replaced edits this machine had not sent it; they stay in {}",
            kept.join(", ")
        );
        (self.notify(
            daemon,
            About::named(None),
            AlertKind::SharedFileKept,
            message,
        ))
        .await;
    }
}

#[cfg(test)]
mod tests;
