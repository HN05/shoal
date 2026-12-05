//! The repositories a test registers, with their local configs.
use anyhow::{Result, bail};
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::hub::numbering::RepositoryNumbering;
use shoal_protocol::model::Repository;

use super::Recorded;
use crate::daemon::Registrations;

impl Registrations for Recorded {
    fn repositories(&self) -> BoxFuture<'_, Result<Vec<Repository>>> {
        let registered = self.registered().into_iter();
        let repositories = registered.map(|r| r.repository).collect();
        Box::pin(async { Ok(repositories) })
    }

    fn register_clone(&self, url: String, name: String) -> BoxFuture<'_, Result<Repository>> {
        Absent.register_clone(url, name)
    }

    fn share_repository_as<'a>(
        &'a self,
        id: &'a RepositoryId,
        url: Option<String>,
    ) -> BoxFuture<'a, Result<()>> {
        let shared = self.change(id, |found| found.repository.shared_url = url);
        Box::pin(async move { shared })
    }

    fn take_repository_numbers(
        &self,
        numbers: Vec<RepositoryNumbering>,
    ) -> BoxFuture<'_, Result<()>> {
        let taken = (numbers.into_iter()).try_for_each(|numbering| {
            self.change(&numbering.repository, |found| {
                found.repository.number = numbering.number;
            })
        });
        Box::pin(async move { taken })
    }

    fn local_config_text<'a>(
        &'a self,
        id: &'a RepositoryId,
    ) -> BoxFuture<'a, Result<Option<String>>> {
        let text = self.local_config(id);
        Box::pin(async move { text })
    }

    /// Keeps a replaced file at `<repository directory>/config.toml.backup`.
    fn take_local_config_copy<'a>(
        &'a self,
        id: &'a RepositoryId,
        expected: Option<String>,
        text: Option<String>,
        keep: bool,
    ) -> BoxFuture<'a, Result<Option<std::path::PathBuf>>> {
        let taken = (|| {
            if self.local_config(id)? != expected {
                bail!("the local config of {id} changed");
            }
            if self.refusing.lock().unwrap().contains(id) {
                bail!("the local config of {id} cannot be written");
            }
            let mut kept = None;
            self.change(id, |found| {
                let backup = found.repository.workspaces_dir.join("config.toml.backup");
                kept = (keep && found.local_config.is_some()).then_some(backup);
                found.local_config = text;
            })?;
            Ok(kept)
        })();
        Box::pin(async move { taken })
    }
}
