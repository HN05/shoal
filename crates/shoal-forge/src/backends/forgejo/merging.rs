use anyhow::Result;
use serde_json::json;

use super::Forgejo;
use crate::{
    backends::github_rest,
    items::{
        item::ItemSteps,
        merging::{Merging, subject_and_body},
    },
    transport::{
        account::Account,
        api::{Refusal, Request, TransportRequests},
    },
};
use shoal_forge_types::{
    ForgeRepo,
    items::{
        action::{MergeMethod, UpdateMethod},
        item::Current,
        link::ItemKind,
        merging::{MarkRefused, MergeRules},
    },
    numbers::PullNumber,
    raw::HttpMethod,
};
use shoal_refs::CommitId;

impl Merging for Forgejo {
    /// Forgejo counts only the commits a comparison's head has beyond its base,
    /// so comparing from the PR's head to its base counts those the head lacks.
    async fn behind(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        number: PullNumber,
    ) -> Result<Option<u64>> {
        let compare = |base: &str, head: &str| {
            format!("compare/{head}...{base}?files=false&stat=false&verification=false")
        };
        github_rest::behind(repo, account, number, compare, "total_commits").await
    }

    /// Forgejo merges only by a named style, so a merge without one takes the
    /// repository's default.
    async fn prepare_merge(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        current: &mut Current,
    ) -> Result<()> {
        let repository = repo.read_repository(account).await?;
        current.merge_style = repository["default_merge_style"].as_str().map(Into::into);
        Ok(())
    }

    async fn merge_rules(&self, repo: &ForgeRepo, account: &Account) -> Result<MergeRules> {
        let repository = repo.read_repository(account).await?;
        Ok(MergeRules {
            deletes_branch: repository["default_delete_branch_after_merge"] == true,
        })
    }

    fn merge(
        &self,
        repo: &ForgeRepo,
        current: &Current,
        method: Option<MergeMethod>,
        message: Option<&str>,
        delete_branch: bool,
    ) -> Result<Vec<Request>> {
        let merge = Merge {
            method,
            message,
            delete_branch,
        };
        Ok(vec![merge_request(repo, current, merge, false)?])
    }

    /// Forgejo merges now when the checks already succeed.
    fn auto_merge(
        &self,
        repo: &ForgeRepo,
        current: &Current,
        method: Option<MergeMethod>,
        message: Option<&str>,
        delete_branch: bool,
    ) -> Result<Vec<Request>> {
        let merge = Merge {
            method,
            message,
            delete_branch,
        };
        Ok(vec![merge_request(repo, current, merge, true)?])
    }

    async fn mark_merged(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        number: PullNumber,
        commit: &CommitId,
    ) -> Result<()> {
        let request = mark_merged_request(repo, number, commit);
        match repo.send_refusable(account, &request, &[405, 409]).await? {
            Ok(_) => Ok(()),
            Err(refusal) => Err(mark_merged_failure(refusal, &request)),
        }
    }

    fn cancel_auto_merge(&self, repo: &ForgeRepo, current: &Current) -> Result<Vec<Request>> {
        Ok(vec![Request::new(
            HttpMethod::Delete,
            merge_endpoint(repo, current.item.number),
            None,
        )])
    }

    fn update_branch(
        &self,
        repo: &ForgeRepo,
        current: &Current,
        method: UpdateMethod,
    ) -> Result<Vec<Request>> {
        let pull = repo.item_endpoint(ItemKind::Pr, current.item.number);
        Ok(vec![Request::new(
            HttpMethod::Post,
            format!("{pull}/update?style={}", method.as_str()),
            None,
        )])
    }
}

fn merge_endpoint(repo: &ForgeRepo, number: u64) -> String {
    format!("{}/merge", repo.item_endpoint(ItemKind::Pr, number))
}

fn mark_merged_request(repo: &ForgeRepo, number: PullNumber, commit: &CommitId) -> Request {
    let body = json!({"Do": "manually-merged", "MergeCommitID": commit.as_str()});
    Request::new(
        HttpMethod::Post,
        merge_endpoint(repo, number.get()),
        Some(body),
    )
}

/// Forgejo answers 405 naming the `manually-merged` style where the repository
/// disallows it, and 409 where the base branch lacks the commit.
fn mark_merged_failure(refusal: Refusal, request: &Request) -> anyhow::Error {
    let reason = match refusal.status {
        405 if refusal.message.contains("manually-merged") => {
            "the repository does not allow marking PRs merged; turn on allow_manual_merge in its settings"
        }
        409 => "the PR's base branch does not hold the commit",
        _ => return refusal.failure(request),
    };
    refusal.failure(request).context(MarkRefused(reason))
}

struct Merge<'a> {
    method: Option<MergeMethod>,
    message: Option<&'a str>,
    delete_branch: bool,
}

fn merge_request(
    repo: &ForgeRepo,
    current: &Current,
    merge: Merge<'_>,
    when_checks_succeed: bool,
) -> Result<Request> {
    let mut body = json!({
        "Do": current.merge_style(merge.method)?,
        "delete_branch_after_merge": merge.delete_branch,
        "head_commit_id": current.read_head()?,
    });
    if let Some(message) = merge.message {
        let (subject, message) = subject_and_body(message);
        body["MergeTitleField"] = json!(subject);
        body["MergeMessageField"] = json!(message);
    }
    if when_checks_succeed {
        body["merge_when_checks_succeed"] = json!(true);
    }
    Ok(Request::new(
        HttpMethod::Post,
        merge_endpoint(repo, current.item.number),
        Some(body),
    ))
}

#[cfg(test)]
mod tests;
