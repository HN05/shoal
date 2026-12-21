use std::{path::Path, time::Duration};

use anyhow::{Context, Result, ensure};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_daemon_base::{
    alerts::NewAlert,
    claims::Claim,
    notifications::{About, AlertKind},
    ownership::paths::real_directory_identity,
};
use shoal_git as git;
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::{model::Repository, time::UnixTime};
use shoal_store::kinds::{OnRemove, Reference};
use shoal_store::repositories::RepositoryKind;
use shoal_store::{Key, Write};

use crate::{Repositories, daemon::Daemon};

pub mod holds;

shoal_store::stored_record! {
    pub(crate) GraceKind(Grace) kind contribution_grace {
        const REFERENCES: &'static [Reference<Grace>] = &[Reference::kind::<RepositoryKind>(
            "repository",
            |grace| Some(Key::new(grace.repository.as_str())),
            OnRemove::Cascade,
        )];

        fn key(grace: &Grace) -> Key {
            Key::new(grace.repository.as_str())
        }
    }
    schema = crate::SCHEMA;
    writer = GraceWriter;
    samples = tests::graces();
}

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct Grace {
    repository: RepositoryId,
    cleanup_at: UnixTime,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    claimed: bool,
}

impl Repositories {
    /// A failure in one does not skip the others; the grace period of one no
    /// longer left alone ends.
    pub async fn sweep_contributions(&self, daemon: &dyn Daemon) -> Result<()> {
        let repositories = self.list();
        self.begin_grace_pass().await?;
        let mut failed = Vec::new();
        for repo in repositories {
            if repo.contribution
                && let Err(error) = self.sweep_contribution(daemon, &repo).await
            {
                failed.push(format!("{}: {error:#}", repo.display_name()));
            }
        }
        self.end_unclaimed_grace().await?;
        ensure!(failed.is_empty(), "{}", failed.join("; "));
        Ok(())
    }

    /// Checking before removal takes its gates leaves the seed build of a
    /// contribution in use alone.
    async fn sweep_contribution(&self, daemon: &dyn Daemon, repo: &Repository) -> Result<()> {
        if self.contribution_in_use(&repo.id)? {
            return Ok(());
        }
        // Nothing else fetches a contribution without workspaces, and its
        // remotes' new commits must be here to keep the checkout's.
        fetch_remotes(&repo.path).await?;
        if self.checkout_has_work(repo).await? {
            return Ok(());
        }
        let grace = self.repository_settings(&repo.id).await?.cleanup.grace();
        if UnixTime::now() < self.claim_grace(&repo.id, grace).await? {
            return Ok(());
        }
        // Read before the removal deletes the checkout with its remotes.
        let fork = fork_url(&repo.path).await?;
        if let Some(removal) = self.remove_finished_contribution(daemon, &repo.id).await? {
            let message = removal_notice(repo, &removal.path, fork.as_deref());
            let alert = NewAlert::shoal(AlertKind::RepositoryRemoved, About::named(None), message);
            self.notifications
                .notify(daemon.coordinators(), alert)
                .await;
        }
        Ok(())
    }

    /// A missing checkout holds none. Remotes are asked which branches they have,
    /// since tracking refs can be stale.
    pub(crate) async fn checkout_has_work(&self, repo: &Repository) -> Result<bool> {
        if !repo.path.is_dir() {
            return Ok(false);
        }
        let advertised = advertised_refs(&repo.path).await?;
        let kept = git::present_heads(&repo.path, &advertised).await?;
        git::status::unretained_work(&repo.path, &kept).await
    }

    fn contribution_in_use(&self, id: &RepositoryId) -> Result<bool> {
        if self.contribution_holds.held(id) {
            return Ok(true);
        }
        crate::uses::in_use(&self.store.state(), &*self.records, id)
    }

    /// Records it in the transaction that checks it, so new work is either seen
    /// here or refused afterwards. The caller holds the `registry` claim, under
    /// which a running `shoal contribute` holds it.
    pub async fn begin_contribution_removal(
        &self,
        repo: &Repository,
        registry: &Claim,
    ) -> Result<bool> {
        if self.contribution_holds.held(&repo.id) {
            return Ok(false);
        }
        let (id, records) = (repo.id.clone(), self.records.clone());
        let directory = real_directory_identity(&repo.path)?;
        let claim = registry.id();
        self.store
            .write(move |tx| {
                if crate::uses::in_use(&tx.state(), &*records, &id)? {
                    return Ok(false);
                }
                crate::removal::begin(tx, &id, directory.as_deref(), claim)?;
                Ok(true)
            })
            .await
    }

    async fn claim_grace(&self, id: &RepositoryId, grace: Duration) -> Result<UnixTime> {
        let started = Grace {
            repository: id.to_owned(),
            cleanup_at: UnixTime::now() + grace,
            claimed: true,
        };
        self.store
            .write(move |tx| {
                let key = Key::new(started.repository.as_str());
                let claimed = match tx.state().get::<GraceKind>(&key) {
                    Some(running) => Grace {
                        claimed: true,
                        ..running.clone()
                    },
                    None => started,
                };
                let cleanup_at = claimed.cleanup_at;
                tx.put(&GraceWriter::new(), claimed);
                Ok(cleanup_at)
            })
            .await
    }

    async fn begin_grace_pass(&self) -> Result<()> {
        self.store
            .write(|tx| {
                unclaim_graces(tx);
                Ok(())
            })
            .await
    }

    /// A grace period no pass claimed stopped qualifying, so a later pass starts
    /// a new one.
    async fn end_unclaimed_grace(&self) -> Result<()> {
        self.store
            .write(|tx| {
                end_unclaimed(tx);
                Ok(())
            })
            .await
    }
}

fn unclaim_graces(tx: &Write<'_>) {
    for grace in tx.state().all::<GraceKind>() {
        let unclaimed = Grace {
            claimed: false,
            ..grace.clone()
        };
        tx.put(&GraceWriter::new(), unclaimed);
    }
}

fn end_unclaimed(tx: &Write<'_>) {
    for grace in tx.state().all::<GraceKind>() {
        if !grace.claimed {
            tx.remove(&GraceWriter::new(), &Key::new(grace.repository.as_str()));
        }
    }
}

async fn fetch_remotes(checkout: &Path) -> Result<()> {
    if !checkout.is_dir() {
        return Ok(());
    }
    for remote in &git::remote_names(checkout).await? {
        git::fetch::remote(checkout, remote)
            .await
            .with_context(|| format!("could not fetch {remote}"))?;
    }
    Ok(())
}

async fn fork_url(checkout: &Path) -> Result<Option<String>> {
    if !checkout.is_dir() {
        return Ok(None);
    }
    git::configured_remote_url(checkout, git::FORK_REMOTE).await
}

/// A later `shoal contribute` reuses the fork.
fn removal_notice(repo: &Repository, path: &Path, fork: Option<&str>) -> String {
    let removed = format!(
        "Removed contribution repository {} at {}",
        repo.display_name(),
        path.display()
    );
    match fork {
        Some(fork) => format!(
            "{removed}. Your fork {fork} stays on the forge; delete it there when you no longer need it"
        ),
        None => removed,
    }
}

async fn advertised_refs(checkout: &Path) -> Result<Vec<git::RemoteHead>> {
    let mut advertised = Vec::new();
    for remote in &git::remote_names(checkout).await? {
        let listed = async {
            let mut refs = git::remote_heads(checkout, remote).await?;
            refs.extend(git::remote_tags(checkout, remote).await?);
            anyhow::Ok(refs)
        };
        advertised.extend(
            listed
                .await
                .with_context(|| format!("could not list the refs of {remote}"))?,
        );
    }
    Ok(advertised)
}

#[cfg(test)]
mod tests;
