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

    async fn list_dependencies(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        number: IssueNumber,
    ) -> Result<Vec<Listed>> {
        let endpoint = repo.repo_endpoint(&blocked_by(number));
        let issues = repo.pages(account, &endpoint).await.hint_login(self)?;
        issues.iter().map(listed).collect()
    }

    /// GitHub reads a PR's number as an issue's, so the blocker's read
    /// tells a PR apart.
    async fn add_dependency(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        number: IssueNumber,
        blocker: &ItemRef,
    ) -> Result<Result<(), Unrecordable>> {
        let blocking = blocker.repository();
        let read =
            Request::get(blocking.repo_endpoint(&format!("issues/{}", blocker.number().get())));
        let issue = blocking.send(account, &read).await.hint_login(self)?;
        if !issue["pull_request"].is_null() {
            return Ok(Err(Unrecordable::Kind(LinkKind::Pr)));
        }
        let id = issue["id"]
            .as_u64()
            .context("the blocking issue has no ID")?;
        let request = add_request(repo, number, id);
        match repo.send_refusable(account, &request, &[410, 422]).await? {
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

/// A blocking issue as GitHub lists it, with its repository's path from
/// its API URL.
fn listed(issue: &Value) -> Result<Listed> {
    let api_url = issue["repository_url"].as_str();
    let path = (api_url.and_then(|url| url.rsplit_once("/repos/")))
        .context("listed blocker has no repository")?
        .1;
    let kind = match issue["pull_request"].is_null() {
        true => LinkKind::Issue,
        false => LinkKind::Pr,
    };
    Ok(Listed {
        path: path.to_owned(),
        kind,
        number: (issue["number"].as_u64()).context("listed blocker has no number")?,
        open: issue["state"] == "open",
        id: Some(issue["id"].as_u64().context("listed blocker has no ID")?),
    })
}

/// Why GitHub would not record a dependency, as its refusal tells: 410
/// where the repository has issues turned off.
fn unrecordable(refusal: &Refusal) -> Option<Unrecordable> {
    match refusal.status {
        410 => Some(Unrecordable::Disabled),
        422 if refusal.message.contains("may only be an issue") => {
            Some(Unrecordable::Kind(LinkKind::Pr))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests;
