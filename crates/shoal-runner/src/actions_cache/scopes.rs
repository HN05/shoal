use shoal_forge_types::ci::runner::JobRun;

/// The refs whose entries a job restores, in the order it looks, and the
/// one ref it saves its entries under, as GitHub scopes them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scopes {
    pub restore: Vec<String>,
    pub save: Option<String>,
}

/// The scopes of a job of `run`, in a repository whose default branch is
/// `default_branch`. A job saves under the ref it ran on: a PR's job under
/// the PR's own ref, which no branch's job restores. It restores its own
/// ref's entries, then the default branch's. A run that names no ref saves
/// nothing.
pub fn scopes(run: &JobRun, default_branch: Option<&str>) -> Scopes {
    let save = run.reference.clone();
    let default = default_branch.map(|branch| format!("refs/heads/{branch}"));
    let mut restore: Vec<String> = save.iter().cloned().collect();
    restore.extend(default.filter(|default| save.as_ref() != Some(default)));
    Scopes { restore, save }
}

#[cfg(test)]
mod tests;
