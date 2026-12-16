use anyhow::Result;
use shoal_core::caches::Layout;
use shoal_git::default_branch::{self, DefaultBranchLookup};

use super::{
    super::{Job, entries::Entries, scopes::scopes, signed::Signer},
    blocking,
};
use crate::{Runner, daemon::Daemon, jobs::claimed::ClaimedJob};

impl Runner {
    /// The job of this machine whose run `signer` names, with its
    /// repository's entries and its scopes.
    pub(super) async fn signed_job(
        &self,
        daemon: &dyn Daemon,
        signer: &Signer,
    ) -> Result<Option<Job>> {
        let claims = self.claimed_jobs().await?;
        let Some(claim) = signed_claim(&claims, signer) else {
            return Ok(None);
        };
        let repository = daemon
            .repositories()
            .repository(&claim.repository_id)
            .await?;
        let default = default_branch::resolve(&repository.path, DefaultBranchLookup::Cached).await;
        let scopes = scopes(
            &claim.job.run,
            default.ok().as_ref().map(|branch| branch.as_str()),
        );
        let directory = blocking(move || Layout::of(&repository).actions()).await?;
        Ok(Some(Job {
            entries: Entries::new(directory),
            scopes,
        }))
    }
}

/// The claim among `claims` of the run `signer` names in its repository.
fn signed_claim<'a>(claims: &'a [ClaimedJob], signer: &Signer) -> Option<&'a ClaimedJob> {
    claims.iter().find(|claim| {
        claim.job.job.run.get().to_string() == signer.run
            && claim.job.run.url.repository().path == signer.repository
    })
}

#[cfg(test)]
mod tests;
