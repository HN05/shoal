use anyhow::{Context, Result, ensure};
use serde_json::Value;
use shoal_refs::{BranchName, CommitId};

use crate::{
    items::create::CreateRequests,
    transport::{account::Account, api::TransportRequests, backend::LoginHint},
};
use shoal_forge_types::{
    ForgeRepo,
    backends::ForgeKind,
    branches::{ForgeBranch, OpenPull},
};

#[shoal_forge_derive::forwarded(ForgeKind, dispatch)]
pub(crate) trait OpenPulls {
    fn open_pulls_path(&self) -> &'static str;

    fn open_pull(&self, repo: &ForgeRepo, value: &Value) -> Result<OpenPull>;

    /// The open PRs from branches of `repo` into the repository it is a fork
    /// of, which its own listing leaves out.
    async fn outgoing_pulls(&self, repo: &ForgeRepo, account: &Account) -> Result<Vec<OpenPull>>;
}

#[shoal_forge_derive::forwarded(ForgeKind, dispatch)]
pub(crate) trait Branches: OpenPulls {
    async fn branches(&self, repo: &ForgeRepo, account: &Account) -> Result<Vec<ForgeBranch>>;
}

pub(crate) struct BranchFields {
    pub name: &'static str,
    pub head: &'static str,
    pub committed_at: Option<&'static str>,
}

impl BranchFields {
    pub(crate) fn read(&self, value: &Value, protected: bool) -> Result<ForgeBranch> {
        let text = |pointer| value.pointer(pointer).and_then(Value::as_str);
        let name = text(self.name).context("the forge listed a branch without a name")?;
        let head = (text(self.head))
            .with_context(|| format!("the forge listed branch {name} without its commit"))?;
        Ok(ForgeBranch {
            name: name.into(),
            head: head.into(),
            committed_at: self.committed_at.and_then(text).map(Into::into),
            protected,
        })
    }
}

#[shoal_forge_derive::extension(pub BranchRequests)]
impl ForgeRepo {
    pub async fn branches(&self, account: &Account) -> Result<Vec<ForgeBranch>> {
        let kind = self.kind();
        kind.branches(self, account).await.hint_login(&kind)
    }

    pub async fn open_pulls(&self, account: &Account) -> Result<Vec<OpenPull>> {
        let kind = self.kind();
        let endpoint = self.repo_endpoint(kind.open_pulls_path());
        let listed = self.pages(account, &endpoint).await.hint_login(&kind)?;
        let mut pulls = (listed.iter())
            .map(|pull| kind.open_pull(self, pull))
            .collect::<Result<Vec<_>>>()?;
        pulls.extend(kind.outgoing_pulls(self, account).await.hint_login(&kind)?);
        Ok(pulls)
    }

    pub async fn ensure_branch_at(
        &self,
        account: &Account,
        branch: &BranchName,
        head: &CommitId,
    ) -> Result<()> {
        let tip = self.branch_commit(account, branch).await?;
        ensure!(
            &tip == head,
            "branch {branch} moved from {head} to {tip} since it was read; list the branches again"
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests;
