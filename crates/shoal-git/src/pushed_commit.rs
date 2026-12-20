use std::path::Path;

use anyhow::Result;
use shoal_refs::CommitId;

/// The commit the ref `destination` has where a push to `remote`, or to
/// its push URL `url`, goes; none when the ref is absent there.
pub async fn pushed_commit(
    repo: &Path,
    remote: &str,
    url: Option<&str>,
    destination: &str,
) -> Result<Option<CommitId>> {
    let url = match url {
        Some(url) => url.to_owned(),
        None => (crate::destinations::push_urls(repo, remote)
            .await?
            .into_iter())
        .next()
        .unwrap_or_else(|| remote.to_owned()),
    };
    let listing = crate::run_isolated(repo, &["ls-remote", "--", &url, destination]).await?;
    Ok(listing.lines().find_map(|line| {
        let (commit, name) = line.split_once('\t')?;
        (name == destination).then(|| commit.into())
    }))
}

#[cfg(test)]
mod tests;
