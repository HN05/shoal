//! Forgejo's issue dependencies, which take PRs too, since its PRs are
//! issues. Forgejo answers 404 where the repository has them turned off.
use anyhow::{Context, Result};
use serde_json::{Value, json};

use super::Forgejo;
use crate::{
    items::{
        dependency::{Dependencies, Listed},
        item::text,
    },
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

impl Dependencies for Forgejo {
    fn blocking_kinds(&self) -> &'static [LinkKind] {
        &[LinkKind::Issue, LinkKind::Pr]
    }

    async fn list_dependencies(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        number: IssueNumber,
    ) -> Result<Vec<Listed>> {
        let endpoint = repo.repo_endpoint(&format!("issues/{number}/dependencies"));
        listed_issues(self, repo, account, endpoint).await
    }

    async fn list_blocked(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        number: IssueNumber,
    ) -> Result<Vec<Listed>> {
        let endpoint = repo.repo_endpoint(&format!("issues/{number}/blocks"));
        listed_issues(self, repo, account, endpoint).await
    }

    async fn add_dependency(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        number: IssueNumber,
        blocker: &ItemRef,
    ) -> Result<Result<(), Unrecordable>> {
        let request = dependency_request(HttpMethod::Post, repo, number, blocker)?;
        let refusal = match repo.send_refusable(account, &request, &[400, 404]).await? {
            Ok(_) => return Ok(Ok(())),
            Err(refusal) => refusal,
        };
        if let Some(reason) = unrecordable(&refusal) {
            return Ok(Err(reason));
        }
        if refusal.status == 404 && !records_dependencies(repo, account).await? {
            return Ok(Err(Unrecordable::Disabled));
        }
        Err(refusal.failure(&request)).hint_login(self)
    }

    async fn remove_dependency(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        number: IssueNumber,
        dependency: &Dependency,
    ) -> Result<()> {
        let request = dependency_request(HttpMethod::Delete, repo, number, &dependency.blocker)?;
        repo.send(account, &request).await.hint_login(self)?;
        Ok(())
    }
}

/// The issues `endpoint`, a list of one issue's dependencies, names; an
/// issue whose repository has dependencies turned off has none.
async fn listed_issues(
    forge: &Forgejo,
    repo: &ForgeRepo,
    account: &Account,
    endpoint: String,
) -> Result<Vec<Listed>> {
    let issues = match repo.refusable_pages(account, &endpoint, &[404]).await? {
        Ok(issues) => issues,
        Err(_) if !records_dependencies(repo, account).await? => return Ok(Vec::new()),
        Err(refusal) => return Err(refusal.failure(&Request::get(endpoint))).hint_login(forge),
    };
    (issues.iter())
        .filter_map(|issue| listed(issue).transpose())
        .collect()
}

/// The request that adds or removes, by `method`, `blocker` as blocking
/// issue `number`.
fn dependency_request(
    method: HttpMethod,
    repo: &ForgeRepo,
    number: IssueNumber,
    blocker: &ItemRef,
) -> Result<Request> {
    let blocking = &blocker.repository().path;
    let (owner, name) = (blocking.split_once('/'))
        .with_context(|| format!("{blocking} is no Forgejo repository path"))?;
    let body = json!({"index": blocker.number().get(), "owner": owner, "repo": name});
    let endpoint = repo.repo_endpoint(&format!("issues/{number}/dependencies"));
    Ok(Request::new(method, endpoint, Some(body)))
}

/// An issue or PR as Forgejo lists it among dependencies; none for one the
/// account cannot read, which Forgejo lists without its repository.
fn listed(issue: &Value) -> Result<Option<Listed>> {
    let Some(path) = text(&issue["repository"]["full_name"]).filter(|path| !path.is_empty()) else {
        return Ok(None);
    };
    let kind = match issue["pull_request"].is_null() {
        true => LinkKind::Issue,
        false => LinkKind::Pr,
    };
    Ok(Some(Listed {
        path,
        kind,
        number: (issue["number"].as_u64()).context("listed dependency has no number")?,
        title: text(&issue["title"]).unwrap_or_default(),
        open: issue["state"] == "open",
        id: None,
    }))
}

/// Why Forgejo would not record a dependency, as its refusal tells.
fn unrecordable(refusal: &Refusal) -> Option<Unrecordable> {
    let cross = refusal.message.contains("CrossRepositoryDependencies");
    (refusal.status == 400 && cross).then_some(Unrecordable::CrossRepository)
}

/// Whether the repository has issues with dependencies turned on.
async fn records_dependencies(repo: &ForgeRepo, account: &Account) -> Result<bool> {
    Ok(dependencies_on(&repo.read_repository(account).await?))
}

/// Whether `repository`, as Forgejo reports it, has its own issues with
/// dependencies turned on.
fn dependencies_on(repository: &Value) -> bool {
    repository["has_issues"] == true
        && repository["internal_tracker"]["enable_issue_dependencies"] == true
}

#[cfg(test)]
mod tests;
