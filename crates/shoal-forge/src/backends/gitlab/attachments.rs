use anyhow::{Context, Result, ensure};

use super::GitLab;
use crate::{
    items::attach::{Attachments, Holder},
    transport::{
        account::Account,
        api::{Request, TransportRequests, Upload, encode},
        download,
        response::Fetched,
    },
};
use shoal_forge_types::{ForgeRepo, items::attach::Attachment};

impl Attachments for GitLab {
    /// GitLab's web routes for uploads take no access token, so the file is read
    /// from the API route that serves the same upload.
    async fn download(&self, repo: &ForgeRepo, account: &Account, url: &str) -> Result<Fetched> {
        let endpoint = api_route(url)?;
        let url = format!("{}://{}/api/v4/{endpoint}", repo.web_scheme(), repo.host);
        download::fetch(repo, account, &url).await
    }

    fn upload(
        &self,
        repo: &ForgeRepo,
        holder: Holder,
        attachment: &Attachment,
        _repository: Option<u64>,
    ) -> Result<Request> {
        ensure!(
            holder == Holder::Repository,
            "GitLab cannot attach files to {holder:?}"
        );
        Ok(Request::upload(
            repo.repo_endpoint("uploads"),
            Upload {
                path: attachment.path.clone(),
                content_type: attachment.content_type(),
                field: Some("file"),
            },
        ))
    }
}

/// An upload's web URL names its project or group by ID,
/// `/-/project/<id>/uploads/<secret>/<file>`, or by path,
/// `/<project path>/uploads/<secret>/<file>` and
/// `/groups/<group path>/-/uploads/<secret>/<file>`.
fn api_route(url: &str) -> Result<String> {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let path = rest.split(['?', '#']).next().unwrap_or_default();
    let segments: Vec<&str> = path.split('/').skip(1).collect();
    route(&segments).context(
        "GitLab downloads only files uploaded to a project or group, such as \
         /-/project/<id>/uploads/<secret>/<file> or /<project path>/uploads/<secret>/<file>",
    )
}

fn route(segments: &[&str]) -> Option<String> {
    let [owner @ .., "uploads", secret, file] = segments else {
        return None;
    };
    let secret_valid =
        !secret.is_empty() && secret.bytes().all(|byte| byte.is_ascii_alphanumeric());
    if !secret_valid || !is_name(file) {
        return None;
    }
    Some(format!(
        "{}/uploads/{secret}/{file}",
        owner_endpoint(owner)?
    ))
}

fn owner_endpoint(segments: &[&str]) -> Option<String> {
    match segments {
        ["-", "project", id] => numeric(id).then(|| format!("projects/{id}")),
        ["-", "group", id] => numeric(id).then(|| format!("groups/{id}")),
        ["groups", group @ .., "-"] if is_path(group) => {
            Some(format!("groups/{}", encode(&group.join("/"), false)))
        }
        [_, _, ..] if is_path(segments) => {
            Some(format!("projects/{}", encode(&segments.join("/"), false)))
        }
        _ => None,
    }
}

fn numeric(id: &str) -> bool {
    !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit())
}

/// A namespace path has no GitLab `-` separator.
fn is_path(segments: &[&str]) -> bool {
    !segments.is_empty()
        && segments
            .iter()
            .all(|segment| is_name(segment) && *segment != "-")
}

fn is_name(segment: &str) -> bool {
    !matches!(segment, "" | "." | "..")
}

#[cfg(test)]
mod tests;
