use anyhow::Result;
use shoal_core::caches::Layout;
use shoal_git::default_branch::{self, DefaultBranchLookup};

use super::{
    super::{Job, endpoint::Secret, entries::Entries, scopes::scopes, signed::Signed},
    blocking,
};
use crate::{Runner, daemon::Daemon, jobs::claimed::ClaimedJob};

impl Runner {
    /// The job of this machine that signed `request`, with its
    /// repository's entries and its scopes.
    pub(super) async fn signed_job(
        &self,
        daemon: &dyn Daemon,
        request: &Signed,
        secret: &Secret,
    ) -> Result<Option<Job>> {
        let claims = self.claimed_jobs().await?;
        let Some(claim) = signed_claim(&claims, request, secret) else {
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

/// The claim among `claims` whose job signed `request` with its own
/// secret, derived from the server's `secret`.
fn signed_claim<'a>(
    claims: &'a [ClaimedJob],
    request: &Signed,
    secret: &Secret,
) -> Option<&'a ClaimedJob> {
    claims.iter().find(|claim| {
        claim.job.job.run.get().to_string() == request.signer.run
            && claim.job.run.url.repository().path == request.signer.repository
            && request.is_signed_with(secret.for_job(&claim.id).expose().as_bytes())
    })
}

#[cfg(test)]
mod tests;
