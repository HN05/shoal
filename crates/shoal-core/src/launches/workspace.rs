//! What a launch that creates or reopens a workspace decides without Git:
//! the branch an issue names, what opening a PR from a fork refuses, and
//! the workspaces of a repository.
use anyhow::{Result, ensure};

use crate::{
    forge::PullRequest,
    model::{Repository, Workspace},
    start_plan::Creation,
};

const BRANCH_NAME_LEN: usize = 32;
const BRANCH_NAME_WORDS: usize = 3;
const FILLER_WORDS: &[&str] = &[
    "a", "an", "and", "are", "as", "at", "be", "by", "for", "from", "in", "is", "it", "its", "of",
    "on", "or", "s", "that", "the", "this", "to", "when", "with",
];

/// `issue-<number>` when the title has no words, so a bare number is never
/// mistaken for a revision.
pub fn issue_branch(number: u64, title: &str) -> String {
    let words = title_words(title);
    if words.is_empty() {
        return format!("issue-{number}");
    }
    let mut name = number.to_string();
    for (index, word) in words.iter().enumerate() {
        let room = BRANCH_NAME_LEN.saturating_sub(name.len() + 1);
        if word.len() > room {
            if index == 0 {
                name.push('-');
                name.push_str(&word[..room]);
            }
            break;
        }
        name.push('-');
        name.push_str(word);
    }
    name
}

fn title_words(title: &str) -> Vec<String> {
    title
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_ascii_lowercase)
        .filter(|word| !FILLER_WORDS.contains(&word.as_str()))
        .take(BRANCH_NAME_WORDS)
        .collect()
}

pub fn ensure_fork_opens(pull: &PullRequest, creation: &Creation) -> Result<()> {
    ensure!(
        creation.path.is_none() && creation.git_profile.is_none() && creation.base.is_none(),
        "PR #{} comes from a fork and opens at its head in a workspace Shoal places; --path, --git-profile and --base apply to a branch",
        pull.number
    );
    Ok(())
}

pub fn repository_workspaces(workspaces: &[Workspace], repo: &Repository) -> Vec<Workspace> {
    (workspaces.iter())
        .filter(|workspace| workspace.repository_id() == &repo.id)
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests;
