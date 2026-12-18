use anyhow::Result;
use serde_json::Value;

use super::Forgejo;
use crate::{
    items::sub_issue::SubIssues,
    transport::{account::Account, api::TransportRequests, backend::LoginHint},
};
use shoal_forge_types::{
    ForgeRepo,
    items::{link::LinkKind, reference::ItemRef},
    numbers::IssueNumber,
};

impl SubIssues for Forgejo {
    async fn referencing_issues(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        number: IssueNumber,
    ) -> Result<Vec<ItemRef>> {
        let endpoint = repo.repo_endpoint(&format!("issues/{number}/timeline"));
        let events = repo.pages(account, &endpoint).await.hint_login(self)?;
        Ok((events.iter())
            .filter_map(|event| referencing_issue(repo, event))
            .collect())
    }
}

/// The issue whose body references the timeline's issue, as the event
/// `issue_ref` records it, on the forge of `repo`. A comment's or a PR's
/// reference is another event.
fn referencing_issue(repo: &ForgeRepo, event: &Value) -> Option<ItemRef> {
    let issue = &event["ref_issue"];
    if event["type"] != "issue_ref" || !issue["pull_request"].is_null() {
        return None;
    }
    let path = issue["repository"]["full_name"].as_str()?;
    let repository = ForgeRepo::on(repo.kind(), repo.host.clone(), path, repo.web_scheme()).ok()?;
    ItemRef::numbered(&repository, LinkKind::Issue, issue["number"].as_u64()?).ok()
}
