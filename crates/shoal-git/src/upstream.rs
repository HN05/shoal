use std::path::Path;

use anyhow::{Context, Result};

use crate::model::Repository;

pub async fn branch(repo: &Repository, local_ref: &str) -> Result<Option<(String, String)>> {
    branch_at(&repo.path, local_ref).await
}

pub async fn branch_at(path: &Path, local_ref: &str) -> Result<Option<(String, String)>> {
    let upstream = crate::remotes::upstream(path, local_ref)
        .await?
        .with_context(|| format!("{local_ref} does not exist"))?;
    Ok(
        (!upstream.remote.is_empty() && crate::strip_local(&upstream.merge).is_some())
            .then_some((upstream.remote, upstream.merge)),
    )
}
