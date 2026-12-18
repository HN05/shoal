use anyhow::Result;
use serde_json::Value;

use super::literal;
use crate::{
    items::sub_issue::SubIssues,
    transport::{
        account::Account,
        api::{TransportRequests, encode},
    },
};
use shoal_forge_types::{
    ForgeRepo,
    backends::bitbucket::Bitbucket,
    items::{link::LinkKind, reference::ItemRef},
    numbers::IssueNumber,
};

impl SubIssues for Bitbucket {
    /// Bitbucket records no cross-references, so its issues whose content
    /// holds `#<number>` stand in for them.
    async fn referencing_issues(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        number: IssueNumber,
    ) -> Result<Vec<ItemRef>> {
        let issues = repo.pages(account, &naming(repo, number)).await?;
        Ok(issues
            .iter()
            .filter_map(|issue| numbered(repo, issue))
            .collect())
    }
}

/// The search for the issues of `repo` whose content holds `#<number>`.
fn naming(repo: &ForgeRepo, number: IssueNumber) -> String {
    let query = encode(
        &format!("content.raw ~ {}", literal(&format!("#{number}"))),
        false,
    );
    repo.repo_endpoint(&format!("issues?q={query}"))
}

fn numbered(repo: &ForgeRepo, issue: &Value) -> Option<ItemRef> {
    ItemRef::numbered(repo, LinkKind::Issue, issue["id"].as_u64()?).ok()
}

#[cfg(test)]
mod tests;
