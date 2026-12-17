use std::path::Path;

use anyhow::{Context, Result};
use shoal_forge::{RepoRequests, items::issue::IssueRequests};
use shoal_forge_types::{
    ForgeRepo,
    items::{
        link::LinkKind,
        reference::{ItemInput, ItemRef},
    },
};
use shoal_git::origin_url;

use crate::Links;

#[derive(Debug, Clone)]
pub struct OpenIssue {
    pub url: ItemRef,
    pub title: String,
    pub labels: Vec<String>,
}

impl Links {
    pub async fn read_open_issue(&self, checkout: &Path, input: &ItemInput) -> Result<OpenIssue> {
        let (forge, url) = self.issue_forge(checkout, input).await?;
        let issue = forge
            .open_issue_details(&self.forges.user_account(), url.issue()?)
            .await?;
        Ok(OpenIssue {
            url,
            title: issue.item.title,
            labels: issue.item.labels,
        })
    }

    pub async fn read_pull_title(&self, checkout: &Path, input: &ItemInput) -> Result<String> {
        let remote = origin_url(checkout)
            .await?
            .context("PR lookup needs an origin remote")?;
        let forge = self.forges.forge(&remote).await?;
        let pull = ItemRef::in_repository(&forge, LinkKind::Pr, input)?;
        Ok(forge
            .pull_request(&self.forges.user_account(), &pull)
            .await?
            .title)
    }

    pub async fn issue_forge(
        &self,
        checkout: &Path,
        input: &ItemInput,
    ) -> Result<(ForgeRepo, ItemRef)> {
        let remote = origin_url(checkout)
            .await?
            .context("issue lookup needs an origin remote")?;
        let forge = self.forges.forge(&remote).await?;
        let issue = ItemRef::in_repository(&forge, LinkKind::Issue, input)?;
        Ok((forge, issue))
    }
}
