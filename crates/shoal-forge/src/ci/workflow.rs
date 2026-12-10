use anyhow::{Context, Result, ensure};

use crate::{RepoRequests, ci::run::workflow_segment, hosts::HostTypes};
use shoal_forge_types::{ForgeRepo, IssueInput, items::link::decode_branch};

const WORKFLOW_URL: &str = "expected a workflow URL ending in /actions/workflows/<file> or \
    /actions?workflow=<file>, or a workflow file's URL";

const FILE_ROUTES: &[(&str, &[&str])] = &[
    ("/blob/", &["/.github/workflows/"]),
    (
        "/src/branch/",
        &[
            "/.forgejo/workflows/",
            "/.gitea/workflows/",
            "/.github/workflows/",
        ],
    ),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkflowLink {
    pub workflow: String,
    pub branch: Option<String>,
}

pub fn is_workflow_url(input: &str) -> bool {
    IssueInput::parse(input) == IssueInput::Url
}

impl WorkflowLink {
    pub(crate) fn parse(url: &str) -> Result<(&str, Self)> {
        ensure!(is_workflow_url(url), WORKFLOW_URL);
        let url = url.split('#').next().unwrap_or_default();
        let (path, query) = url.split_once('?').unwrap_or((url, ""));
        let path = path.trim_end_matches('/');
        let (repository, workflow, branch) = page(path, query)
            .or_else(|| file(path))
            .context(WORKFLOW_URL)?;
        let branch = branch.map(decode_branch).transpose()?;
        ensure!(
            branch.as_ref().is_none_or(|branch| !branch.is_empty()),
            "the workflow file's URL names no branch"
        );
        Ok((
            repository,
            Self {
                workflow: workflow_segment(workflow)?.into(),
                branch,
            },
        ))
    }
}

/// GitHub's `…/actions/workflows/<file>`, or Forgejo's
/// `…/actions?workflow=<file>`.
fn page<'a>(path: &'a str, query: &'a str) -> Option<(&'a str, &'a str, Option<&'a str>)> {
    if let Some((repository, workflow)) = path.rsplit_once("/actions/workflows/") {
        return (!workflow.contains('/')).then_some((repository, workflow, None));
    }
    let repository = path.strip_suffix("/actions")?;
    let workflow = query
        .split('&')
        .find_map(|pair| pair.strip_prefix("workflow="))?;
    Some((repository, workflow, None))
}

fn file(path: &str) -> Option<(&str, &str, Option<&str>)> {
    FILE_ROUTES.iter().find_map(|(marker, directories)| {
        let (repository, rest) = path.split_once(marker)?;
        directories.iter().find_map(|directory| {
            let (branch, workflow) = rest.split_once(directory)?;
            (!workflow.contains('/')).then_some((repository, workflow, Some(branch)))
        })
    })
}

#[shoal_forge_derive::extension(pub WorkflowRequests)]
impl ForgeRepo {
    pub async fn resolve_workflow_url(
        url: &str,
        hosts: &impl HostTypes,
    ) -> Result<(Self, WorkflowLink)> {
        let (repository, link) = WorkflowLink::parse(url)?;
        Ok((Self::resolve(repository, hosts).await?, link))
    }
}

#[cfg(test)]
mod tests;
