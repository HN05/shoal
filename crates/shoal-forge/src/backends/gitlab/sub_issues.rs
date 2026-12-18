use anyhow::Result;

use super::GitLab;
use crate::{
    items::sub_issue::{SubIssues, section},
    transport::{account::Account, api::TransportRequests, backend::LoginHint},
};
use shoal_forge_types::{ForgeRepo, items::reference::ItemRef, numbers::IssueNumber};

impl SubIssues for GitLab {
    async fn referencing_issues(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        number: IssueNumber,
    ) -> Result<Vec<ItemRef>> {
        let endpoint = repo.repo_endpoint(&format!("issues/{number}/notes"));
        let notes = repo.pages(account, &endpoint).await.hint_login(self)?;
        Ok((notes.iter())
            .filter(|note| note["system"] == true)
            .filter_map(|note| mentioning_issue(repo, note["body"].as_str()?))
            .collect())
    }
}

/// The issue a system note such as "mentioned in issue group/app#12"
/// names, whose description or comment references the note's issue.
/// Older GitLab leaves out "issue", and a merge request is `!12`.
fn mentioning_issue(repo: &ForgeRepo, body: &str) -> Option<ItemRef> {
    let named = body.strip_prefix("mentioned in ")?;
    let named = named.strip_prefix("issue ").unwrap_or(named).trim();
    section::numbered_reference(repo, named)
}

#[cfg(test)]
mod tests;
