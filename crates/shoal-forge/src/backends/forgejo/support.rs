//! What Forgejo and Gitea support, release by release.
use anyhow::Result;

use super::version;
use crate::{capability::ServerSupport, transport::account::Account};
use shoal_forge_types::{
    ForgeRepo,
    backends::forgejo::Forgejo,
    capability::{Capability, Support, Supports},
};

impl ServerSupport for Forgejo {
    /// Forgejo reruns runs and jobs through its API from release 17 and
    /// hands a runner a named job from release 15; Gitea does neither.
    async fn server_support(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        capability: Capability,
    ) -> Result<Support> {
        let supported = match capability {
            Capability::RerunJobs => version::reruns(repo, account).await?,
            Capability::RunJobs => version::runs_jobs(repo, account).await?,
            _ => false,
        };
        if supported {
            return Ok(Support::Supported);
        }
        Ok(self.support(capability))
    }
}
