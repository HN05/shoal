use anyhow::{Context, Result};
use serde_json::{Value, json};

use super::GitHub;
use crate::{
    items::sub_issue::{SubIssueEdit, SubIssues, section},
    transport::{
        account::Account,
        api::{Request, TransportRequests},
        backend::LoginHint,
    },
};
use shoal_forge_types::{
    ForgeRepo,
    items::{link::LinkKind, reference::ItemRef},
    numbers::IssueNumber,
    raw::HttpMethod,
};

const PARENT: &str = "query($owner: String!, $name: String!, $number: Int!) {
  repository(owner: $owner, name: $name) { issue(number: $number) { parent { url } } }
}";

impl SubIssues for GitHub {
    async fn list_sub_issues(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        number: IssueNumber,
    ) -> Result<Vec<ItemRef>> {
        let endpoint = repo.repo_endpoint(&format!("issues/{number}/sub_issues"));
        let issues = repo.pages(account, &endpoint).await.hint_login(self)?;
        issues.iter().map(issue_url).collect()
    }

    async fn list_parents(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        number: IssueNumber,
    ) -> Result<Vec<ItemRef>> {
        let request = parent_request(repo, number)?;
        let response = repo.send(account, &request).await.hint_login(self)?;
        parent(&response)
            .map(Option::into_iter)
            .map(Iterator::collect)
    }

    async fn add_sub_issue(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        number: IssueNumber,
        child: &ItemRef,
    ) -> Result<SubIssueEdit> {
        let listed = self.list_sub_issues(repo, account, number).await?;
        if listed.iter().any(|issue| section::same(issue, child)) {
            return Ok(SubIssueEdit::Unchanged);
        }
        let id = issue_id(account, child).await.hint_login(self)?;
        let endpoint = repo.repo_endpoint(&format!("issues/{number}/sub_issues"));
        let request = sub_issue_request(HttpMethod::Post, endpoint, id);
        repo.send(account, &request).await.hint_login(self)?;
        Ok(SubIssueEdit::Recorded)
    }

    async fn remove_sub_issue(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        number: IssueNumber,
        child: &ItemRef,
    ) -> Result<SubIssueEdit> {
        let listed = self.list_sub_issues(repo, account, number).await?;
        if !listed.iter().any(|issue| section::same(issue, child)) {
            return Ok(SubIssueEdit::Unchanged);
        }
        let id = issue_id(account, child).await.hint_login(self)?;
        let endpoint = repo.repo_endpoint(&format!("issues/{number}/sub_issue"));
        let request = sub_issue_request(HttpMethod::Delete, endpoint, id);
        repo.send(account, &request).await.hint_login(self)?;
        Ok(SubIssueEdit::Recorded)
    }
}

/// GitHub names a sub-issue by the issue's ID, not its number.
async fn issue_id(account: &Account, issue: &ItemRef) -> Result<u64> {
    let repo = issue.repository();
    let endpoint = repo.repo_endpoint(&format!("issues/{}", issue.number().get()));
    let read = repo.send(account, &Request::get(endpoint)).await?;
    read["id"].as_u64().context("GitHub gave the issue no ID")
}

fn sub_issue_request(method: HttpMethod, endpoint: String, id: u64) -> Request {
    Request::new(method, endpoint, Some(json!({ "sub_issue_id": id })))
}

fn parent_request(repo: &ForgeRepo, number: IssueNumber) -> Result<Request> {
    let (owner, name) = (repo.path.split_once('/')).context("a GitHub repository is owner/name")?;
    let variables = json!({ "owner": owner, "name": name, "number": number.get() });
    let body = json!({ "query": PARENT, "variables": variables });
    Ok(Request::new(HttpMethod::Post, "graphql".into(), Some(body)).reading())
}

fn parent(response: &Value) -> Result<Option<ItemRef>> {
    let issue = &response["data"]["repository"]["issue"];
    anyhow::ensure!(!issue.is_null(), "GitHub found no such issue");
    match issue["parent"]["url"].as_str() {
        Some(url) => ItemRef::parse_kind(LinkKind::Issue, url).map(Some),
        None => Ok(None),
    }
}

fn issue_url(issue: &Value) -> Result<ItemRef> {
    let url = issue["html_url"]
        .as_str()
        .context("a listed sub-issue has no URL")?;
    ItemRef::parse_kind(LinkKind::Issue, url)
}

#[cfg(test)]
mod tests;
