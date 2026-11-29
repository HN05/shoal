//! The registered repository a name names, found by the forge of each
//! registered checkout's origin.
use anyhow::{Context, Result, bail};
use shoal_core::repository::remote_url_from_path;
use shoal_protocol::model::Repository;

use crate::{Links, daemon::Daemon};

impl Links {
    /// The registered repository `named` names, as OWNER/NAME on its forge
    /// or by URL; none for another repository or without a name. A name two
    /// registrations answer to is refused, naming both.
    pub async fn registered_named(
        &self,
        daemon: &dyn Daemon,
        named: Option<&str>,
    ) -> Result<Option<Repository>> {
        let Some(named) = named else {
            return Ok(None);
        };
        let mut found = Vec::new();
        for repository in daemon.repositories().repositories().await? {
            if self.answers_to(&repository, named).await? {
                found.push(repository);
            }
        }
        ensure_one(named, &found)?;
        Ok(found.pop())
    }

    /// Whether the registered `repository` is the one `named` names: never
    /// for a checkout without an origin, while any other failure to tell
    /// refuses rather than passing for another repository.
    async fn answers_to(&self, repository: &Repository, named: &str) -> Result<bool> {
        let path = &repository.path;
        let remote = (self.file_access)
            .checked(&self.notifications, path, remote_url_from_path(path))
            .await?;
        let Some(remote) = remote else {
            return Ok(false);
        };
        let matches = async {
            let own = self.forges.forge(&remote).await?;
            anyhow::Ok(self.forges.named_forge(&own, named).await? == own)
        };
        (matches.await).with_context(|| {
            let name = repository.display_name();
            format!("cannot tell whether {named} is the registered repository {name}")
        })
    }
}

/// Refuse a name `found` lists several registered repositories for,
/// naming each.
fn ensure_one(named: &str, found: &[Repository]) -> Result<()> {
    if found.len() > 1 {
        let names: Vec<String> = (found.iter())
            .map(|repo| format!("{} ({})", repo.display_name(), repo.id))
            .collect();
        bail!(
            "{named} names several registered repositories: {}; name one by its URL",
            names.join(", ")
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests;
