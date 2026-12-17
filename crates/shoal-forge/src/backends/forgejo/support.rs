use anyhow::Result;

use super::version;
use crate::{capability::ServerSupport, transport::account::Account};
use shoal_forge_types::{
    ForgeRepo,
    backends::forgejo::Forgejo,
    capability::{Capability, Support, Supports},
};

const EXCLUSIVE_LABELS_RELEASE: &str =
    "that needs a server that serves the Gitea 1.19 API or later";

impl ServerSupport for Forgejo {
    /// Forgejo reruns runs and jobs through its API from release 17 and hands a
    /// runner a named job from release 15; Gitea does neither. Both mark labels
    /// exclusive from the Gitea 1.19 API on, and earlier servers ignore the
    /// setting.
    async fn server_support(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        capability: Capability,
    ) -> Result<Support> {
        if capability == Capability::ExclusiveLabels {
            return Ok(match version::exclusive_labels(repo, account).await? {
                true => Support::Supported,
                false => Support::Unsupported(Some(EXCLUSIVE_LABELS_RELEASE)),
            });
        }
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
