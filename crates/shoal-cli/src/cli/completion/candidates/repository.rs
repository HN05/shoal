//! The registered repositories, and the refs and branch names of the
//! repository the shell is in.
use std::path::Path;

use anyhow::Result;
use clap_complete::engine::CompletionCandidate;

use super::super::decorate::Target;

/// The refs or branch names of the repository at `directory`, as `target`
/// asks; `complete` drops the names local and remote branches share.
pub(super) async fn branch_candidates(
    directory: &Path,
    target: Target,
) -> Result<Vec<CompletionCandidate>> {
    let root = shoal_core::git::worktree_root(directory).await?;
    let names = match target {
        Target::Refs => shoal_core::git::branch::selectors(&root).await?,
        _ => {
            let names = shoal_core::git::branch::names_in_use(&root).await?;
            // A clone's `origin/HEAD` names the branch it points at, not one
            // of its own.
            (names.into_iter())
                .filter(|name| name.as_str() != "HEAD")
                .map(|name| name.to_string())
                .collect()
        }
    };
    Ok(names.into_iter().map(CompletionCandidate::new).collect())
}

pub(super) fn repository_candidates(
    repos: &[crate::model::Repository],
    current: &str,
) -> Vec<CompletionCandidate> {
    let mut candidates = vec![];
    for repo in repos {
        let name = repo.display_name();
        let unique =
            repo.name.is_some() || repos.iter().filter(|r| r.display_name() == name).count() == 1;
        let target = if unique {
            name.to_owned()
        } else {
            repo.path.to_string_lossy().into_owned()
        };
        candidates.push(CompletionCandidate::new(target).help(Some(repo.source.clone().into())));
        if !current.is_empty() {
            for alternate in [
                &repo.id.to_string(),
                &repo.source,
                &repo.path.to_string_lossy().into_owned(),
            ] {
                if alternate.starts_with(current) {
                    candidates.push(
                        CompletionCandidate::new(alternate.clone())
                            .help(Some(name.to_owned().into())),
                    );
                }
            }
        }
    }
    candidates
}
