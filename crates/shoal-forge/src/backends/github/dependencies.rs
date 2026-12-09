//! GitHub's issue dependencies, which link only issues, each named by its
//! ID across GitHub rather than its number.
use anyhow::{Context, Result};
use serde_json::{Value, json};

use super::GitHub;
use crate::{
    items::dependency::{Dependencies, Listed},
    transport::{
        account::Account,
        api::{Refusal, Request, TransportRequests},
        backend::LoginHint,
    },
};
use shoal_forge_types::{
    ForgeRepo,
    items::{
        dependency::{Dependency, Unrecordable},
        link::LinkKind,
        reference::ItemRef,
    },
    numbers::IssueNumber,
    raw::HttpMethod,
};

impl Dependencies for GitHub {
    fn blocking_kinds(&self) -> &'static [LinkKind] {
        &[LinkKind::Issue]
    }

    /// An issue of a repository with issues turned off, which GitHub
    /// answers with 410, has none.
    async fn list_dependencies(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        number: IssueNumber,
    ) -> Result<Vec<Listed>> {
        let endpoint = repo.repo_endpoint(&blocked_by(number));
        let read = repo.refusable_pages(account, &endpoint, &[GONE]).await;
        match read.hint_login(self)? {
            Ok(issues) => issues.iter().map(listed).collect(),
            Err(_) => Ok(Vec::new()),
        }
    }

    async fn list_blocked(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        number: IssueNumber,
    ) -> Result<Vec<Listed>> {
        let endpoint = repo.repo_endpoint(&format!("issues/{number}/dependencies/blocking"));
        let read = repo.refusable_pages(account, &endpoint, &[GONE]).await;
        match read.hint_login(self)? {
            Ok(issues) => issues.iter().map(listed).collect(),
            Err(_) => Ok(Vec::new()),
        }
    }

    async fn add_dependency(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        number: IssueNumber,
        blocker: &ItemRef,
    ) -> Result<Result<(), Unrecordable>> {
        let id = match blocking_issue_id(account, blocker).await.hint_login(self)? {
            Ok(id) => id,
            Err(reason) => return Ok(Err(reason)),
        };
        let request = add_request(repo, number, id);
        match repo.send_refusable(account, &request, &[GONE, 422]).await? {
            Ok(_) => Ok(Ok(())),
            Err(refusal) => match unrecordable(&refusal) {
                Some(reason) => Ok(Err(reason)),
                None => Err(refusal.failure(&request)),
            },
        }
    }

    async fn remove_dependency(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        number: IssueNumber,
        dependency: &Dependency,
    ) -> Result<()> {
        let id = (dependency.id).context("GitHub removes a dependency by the blocker's ID")?;
        let endpoint = repo.repo_endpoint(&format!("{}/{id}", blocked_by(number)));
        let request = Request::new(HttpMethod::Delete, endpoint, None);
        repo.send(account, &request).await.hint_login(self)?;
        Ok(())
    }
}

/// The status GitHub answers for the issues of a repository that has them
/// turned off.
const GONE: u16 = 410;

/// The ID across GitHub of the issue `blocker`, or why it cannot block one.
async fn blocking_issue_id(
    account: &Account,
    blocker: &ItemRef,
) -> Result<Result<u64, Unrecordable>> {
    let repo = blocker.repository();
    let endpoint = repo.repo_endpoint(&format!("issues/{}", blocker.number().get()));
    let read = Request::get(endpoint);
    match repo.send_refusable(account, &read, &[GONE]).await? {
        Ok(issue) => blocking_id(&issue),
        Err(_) => Ok(Err(Unrecordable::Disabled)),
    }
}

/// The ID of `issue`, as GitHub reports it, unless it is a PR: GitHub
/// reads a PR's number as an issue's.
fn blocking_id(issue: &Value) -> Result<Result<u64, Unrecordable>> {
    if !issue["pull_request"].is_null() {
        return Ok(Err(Unrecordable::Kind(LinkKind::Pr)));
    }
    let id = issue["id"]
        .as_u64()
        .context("the blocking issue has no ID")?;
    Ok(Ok(id))
}

/// The path of issue `number`'s blocking issues, under its repository.
fn blocked_by(number: IssueNumber) -> String {
    format!("issues/{number}/dependencies/blocked_by")
}

/// The request that records the issue with ID `id` as blocking issue
/// `number`.
fn add_request(repo: &ForgeRepo, number: IssueNumber, id: u64) -> Request {
    let endpoint = repo.repo_endpoint(&blocked_by(number));
    Request::new(HttpMethod::Post, endpoint, Some(json!({ "issue_id": id })))
}

/// An issue as GitHub lists it among dependencies, with its repository's
/// path from its API URL.
fn listed(issue: &Value) -> Result<Listed> {
    let api_url = issue["repository_url"].as_str();
    let path = (api_url.and_then(|url| url.rsplit_once("/repos/")))
        .context("listed dependency has no repository")?
        .1;
    let kind = match issue["pull_request"].is_null() {
        true => LinkKind::Issue,
        false => LinkKind::Pr,
    };
    Ok(Listed {
        path: path.to_owned(),
        kind,
        number: (issue["number"].as_u64()).context("listed dependency has no number")?,
        title: issue["title"].as_str().unwrap_or_default().to_owned(),
        open: issue["state"] == "open",
        id: Some(
            issue["id"]
                .as_u64()
                .context("listed dependency has no ID")?,
        ),
    })
}

/// Why GitHub would not record a dependency, as its refusal tells.
fn unrecordable(refusal: &Refusal) -> Option<Unrecordable> {
    match refusal.status {
        GONE => Some(Unrecordable::Disabled),
        422 if refusal.message.contains("may only be an issue") => {
            Some(Unrecordable::Kind(LinkKind::Pr))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests;
