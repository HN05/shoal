//! The registered repositories, the branches Shoal kept of them, and the
//! refs and branch names of the repository the shell is in.
use std::path::Path;

use anyhow::Result;
use clap_complete::engine::CompletionCandidate;

use super::super::decorate::Target;
use crate::client::connection::CommandPaths;
use shoal_protocol::model::KeptBranch;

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

/// The branches Shoal kept, only `repository`'s when it names one.
pub(super) async fn kept_branches(
    paths: &CommandPaths,
    repository: Option<String>,
) -> Result<Vec<CompletionCandidate>> {
    let kept = crate::client::repositories::kept_branches(paths, repository).await?;
    Ok(kept_branch_candidates(&kept))
}

/// Each kept branch by its name, described by its repository and its last
/// commit's subject.
pub(in crate::cli::completion) fn kept_branch_candidates(
    kept: &[KeptBranch],
) -> Vec<CompletionCandidate> {
    (kept.iter())
        .map(|branch| {
            let help = format!("{}: {}", branch.repository, branch.subject);
            CompletionCandidate::new(branch.branch.to_string()).help(Some(help.into()))
        })
        .collect()
}
