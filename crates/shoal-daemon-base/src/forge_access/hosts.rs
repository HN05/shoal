//! Which forge each host serves, as `docs/design/forge.md` decides it, and
//! the repositories that remotes, items and checkouts name on those forges.
use std::{future::Future, path::Path};

use anyhow::{Context, Result, anyhow};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_core::config::forges;
use shoal_forge::{
    RepoRequests,
    ci::workflow::{WorkflowLink, WorkflowRequests},
    hosts::{self, HostTypes},
    items::reference::ReferenceRequests,
};
use shoal_protocol::model::Repository;
use shoal_store::Key;

use super::ForgeAccess;
use crate::{
    forge::{ForgeRepo, backends::ForgeKind, items::reference::ItemRef},
    log,
};

/// The answers of [`ForgeAccess`], asking new hosts with the user's logins.
pub struct ForgeHosts<'a>(&'a ForgeAccess);

impl HostTypes for ForgeHosts<'_> {
    fn forge_type(
        &self,
        host: &str,
        scheme: &'static str,
    ) -> impl Future<Output = Result<ForgeKind>> + Send {
        self.0.host_type(host, scheme)
    }
}

/// A recorded answer: the host, its forge, and the scheme it was asked over.
type Recorded = (String, ForgeKind, String);

shoal_store::stored_record! {
    /// What a host answered, by the host.
    pub(crate) HostKind(StoredHost) kind forge_hosts {
        fn key(host: &StoredHost) -> Key {
            Key::new(host.host.as_str())
        }
    }
    schema = crate::SCHEMA;
    writer = HostWriter;
    samples = tests::hosts();
}

/// A host, the forge it serves, and the scheme it was asked over.
#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredHost {
    host: String,
    kind: ForgeKind,
    scheme: String,
}

/// A recorded host that now serves another forge, which Shoal uses from now on.
pub struct Change {
    pub(super) from: ForgeKind,
    pub(super) to: ForgeKind,
}

impl Change {
    /// What changed for `host`, for the user.
    pub fn message(&self, host: &str) -> String {
        let Self { from, to } = self;
        format!("{host} now answers as {to} instead of {from}; Shoal uses {to} from now on")
    }
}

impl ForgeAccess {
    /// The forge each host serves, as the forge crate's lookups ask it.
    pub fn hosts(&self) -> ForgeHosts<'_> {
        ForgeHosts(self)
    }

    /// The repository the remote or web URL `remote` names, on the forge
    /// its host serves.
    pub async fn forge(&self, remote: &str) -> Result<ForgeRepo> {
        ForgeRepo::resolve(remote, &self.hosts()).await
    }

    /// The forge the repository of `item` is on.
    pub async fn item_forge(&self, item: &ItemRef) -> Result<ForgeRepo> {
        item.forge(&self.hosts()).await
    }

    /// The repository `named` names, as OWNER/NAME on the forge of `own`
    /// or as a repository URL on any forge.
    pub async fn named_forge(&self, own: &ForgeRepo, named: &str) -> Result<ForgeRepo> {
        own.resolve_named(named, &self.hosts()).await
    }

    /// The repository the workflow URL `url` names, with the workflow and
    /// the branch it names.
    pub async fn workflow_forge(&self, url: &str) -> Result<(ForgeRepo, WorkflowLink)> {
        ForgeRepo::resolve_workflow_url(url, &self.hosts()).await
    }

    /// The forge of the `origin` of the checkout or worktree at `path`.
    pub async fn origin_forge(&self, path: &Path) -> Result<ForgeRepo> {
        let remote = shoal_git::origin_url(path)
            .await?
            .context("forge actions need an origin remote")?;
        self.forge(&remote).await
    }

    /// The forge of the registered checkout's `origin`.
    pub async fn checkout_forge(&self, repository: &Repository) -> Result<ForgeRepo> {
        self.origin_forge(&repository.path).await
    }

    /// The forge `host` serves, asking it over `scheme` when neither a pin,
    /// its name nor a recorded answer says.
    pub async fn host_type(&self, host: &str, scheme: &'static str) -> Result<ForgeKind> {
        if let Some(kind) = self.config.current().machine.forges.settled(host) {
            return Ok(kind);
        }
        if let Some(kind) = self.recorded_forge_type(host) {
            return Ok(kind);
        }
        // Another lookup may have asked the host while this one waited.
        let _gate = self.gates.lock_forge_host(host).await;
        if let Some(kind) = self.recorded_forge_type(host) {
            return Ok(kind);
        }
        self.ask_forge_type(host, scheme).await
    }

    /// Ask `host` which forge it serves and record the answer.
    async fn ask_forge_type(&self, host: &str, scheme: &'static str) -> Result<ForgeKind> {
        let kind = hosts::probe(host, scheme, &self.user_account())
            .await
            .map_err(|error| {
                anyhow!(
                    "{error}; {} ({})",
                    forges::setting(host),
                    error.root_cause()
                )
            })?;
        self.record_forge_host(host, kind, scheme).await?;
        Ok(kind)
    }

    fn recorded_forge_type(&self, host: &str) -> Option<ForgeKind> {
        let state = self.store.state();
        state
            .get::<HostKind>(&Key::new(host))
            .map(|stored| stored.kind)
    }

    /// The recorded hosts, by host.
    fn recorded_forge_hosts(&self) -> Vec<Recorded> {
        (self.store.state().all::<HostKind>())
            .map(|stored| (stored.host.clone(), stored.kind, stored.scheme.clone()))
            .collect()
    }

    pub(super) async fn record_forge_host(
        &self,
        host: &str,
        kind: ForgeKind,
        scheme: &str,
    ) -> Result<()> {
        let stored = StoredHost {
            host: host.to_owned(),
            kind,
            scheme: scheme.to_owned(),
        };
        self.store
            .write(move |tx| {
                tx.put(&HostWriter::new(), stored);
                Ok(())
            })
            .await
    }

    /// Ask every recorded host again, recording each new answer, and return
    /// the hosts whose forge changed; a pinned host is not asked.
    pub async fn recheck_forge_hosts(&self) -> Result<Vec<(String, Change)>> {
        let recorded = self.recorded_forge_hosts();
        let rechecked = futures_util::future::join_all(recorded.into_iter().map(
            |(host, kind, scheme)| async move {
                let change = self.recheck_forge_host(&host, kind, &scheme).await;
                change.map(|change| (host, change))
            },
        ))
        .await;
        Ok(rechecked.into_iter().flatten().collect())
    }

    /// A host Shoal cannot reach keeps the forge it answered before.
    async fn recheck_forge_host(
        &self,
        host: &str,
        recorded: ForgeKind,
        scheme: &str,
    ) -> Option<Change> {
        if self.config.current().machine.forges.pinned(host).is_some() {
            return None;
        }
        let scheme = if scheme == "http" { "http" } else { "https" };
        let _gate = self.gates.lock_forge_host(host).await;
        match self.ask_forge_type(host, scheme).await {
            Ok(kind) if kind != recorded => Some(Change {
                from: recorded,
                to: kind,
            }),
            Ok(_) => None,
            Err(error) => {
                log!("{host} not asked again; keeping {recorded}: {error:#}");
                None
            }
        }
    }
}

#[cfg(test)]
mod tests;
