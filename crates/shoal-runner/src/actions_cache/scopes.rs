use shoal_forge_types::ci::runner::JobRun;

/// A job saves under the ref it ran on, as GitHub scopes entries: a PR's job
/// saves under the PR's own ref, which no branch's job restores.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scopes {
    pub restore: Vec<String>,
    pub save: Option<String>,
}

pub fn scopes(run: &JobRun, default_branch: Option<&str>) -> Scopes {
    let save = run.reference.clone();
    let default = default_branch.map(|branch| format!("refs/heads/{branch}"));
    let mut restore: Vec<String> = save.iter().cloned().collect();
    restore.extend(default.filter(|default| save.as_ref() != Some(default)));
    Scopes { restore, save }
}

#[cfg(test)]
mod tests;
