use super::{MergeWarning, Repository, Workspace, WorktreeRef, WorktreeSelector};
use crate::forge::items::action::MergeMethod;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_refs::{BranchName, CommitId};
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "path", rename_all = "snake_case")]
pub enum MergePath {
    Pr {
        pr: crate::forge::items::reference::ItemRef,
    },
    Local,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PulledBranch {
    pub branch: BranchName,
    pub repository_id: RepositoryId,
    pub previous_commit: CommitId,
    pub commit: CommitId,
    pub updated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skipped: Option<String>,
}

impl PulledBranch {
    pub fn unchanged(
        repo: &Repository,
        branch: &BranchName,
        commit: CommitId,
        skipped: String,
    ) -> Self {
        Self {
            branch: branch.clone(),
            repository_id: repo.id.clone(),
            previous_commit: commit.clone(),
            commit,
            updated: false,
            skipped: Some(skipped),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MergedBranch {
    pub workspace_id: SpaceId,
    pub repository_id: RepositoryId,
    pub branch: BranchName,
    pub default_branch: BranchName,
    pub previous_commit: CommitId,
    pub commit: CommitId,
    pub method: MergeMethod,
    pub updated: bool,
    pub fast_forward: bool,
    pub default_refresh: PulledBranch,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pushed_to: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MergePlan {
    pub workspace: Workspace,
    pub branch: BranchName,
    pub repo: Repository,
    pub source: CommitId,
    pub method: MergeMethod,
    /// A squash merge's commit message, which Git's otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    pub checkout: Option<PathBuf>,
    pub merge_temporaries: Vec<PathBuf>,
    pub default_refresh: PulledBranch,
    pub push: Option<MergePush>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct UnmergePlan {
    pub workspace: Workspace,
    pub repo: Repository,
    pub default_branch: BranchName,
    pub checkout: Option<PathBuf>,
    pub merge: i64,
    pub branch: BranchName,
    pub source: CommitId,
    /// The default branch's commit before the merge, and after it.
    pub previous: CommitId,
    pub result: CommitId,
    /// The default branch's commit when the unmerge was planned: the
    /// merge's result when it is the latest merge, a later commit otherwise.
    pub tip: CommitId,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Unmerged {
    pub workspace_id: SpaceId,
    pub repository_id: RepositoryId,
    pub branch: BranchName,
    pub default_branch: BranchName,
    pub source: CommitId,
    pub previous_commit: CommitId,
    pub commit: CommitId,
    /// The commits after the merge replayed onto the commit before it; none
    /// when it was the latest merge.
    pub replayed: u64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub branch_recreated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MergePush {
    pub remote: String,
    pub reference: String,
}

impl MergePush {
    /// Where `default` goes, as `origin`, or as `origin/release` when the
    /// remote branch has another name.
    pub fn destination(&self, default: &BranchName) -> String {
        match self.branch() == default {
            true => self.remote.clone(),
            false => self.remote_branch(),
        }
    }

    pub fn remote_branch(&self) -> String {
        format!("{}/{}", self.remote, self.branch())
    }

    pub fn branch(&self) -> &str {
        self.reference
            .strip_prefix("refs/heads/")
            .unwrap_or(&self.reference)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MergeOptions {
    /// Whether to push the default branch to its upstream afterwards, else
    /// as `[merge] push` says on the machine that merges.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub push: Option<bool>,
    /// The method, else `[merge] method`, else a merge commit or
    /// fast-forward.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<MergeMethod>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// What the user confirmed, which the merge must still be when it starts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirmed: Option<MergeConfirmation>,
    /// The worker of the recorded merge that runs this merge execution,
    /// which records the execution's plan before it merges.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worker: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MergeConfirmation {
    pub head: CommitId,
    pub method: MergeMethod,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    pub default_commit: CommitId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub push: Option<MergePush>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changed_on_both_sides: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MergePreview {
    pub workspace_id: SpaceId,
    pub branch: BranchName,
    pub head: CommitId,
    pub method: MergeMethod,
    /// A squash merge's commit message, which Git's otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    pub default_branch: BranchName,
    pub default_commit: CommitId,
    pub commits: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub push_to: Option<MergePush>,
    /// Commits of the default branch that its push destination lacks, which
    /// the push publishes too.
    #[serde(default)]
    pub unpushed: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<MergeWarning>,
    /// Whether the merge asks its caller before it pushes: the user's that
    /// pushes where `[merge] confirm` is on, on the machine that merges.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub asks_before_push: bool,
}

impl MergePreview {
    pub fn confirmation(&self) -> MergeConfirmation {
        MergeConfirmation {
            head: self.head.clone(),
            method: self.method,
            message: self.message.clone(),
            default_commit: self.default_commit.clone(),
            push: self.push_to.clone(),
            changed_on_both_sides: self.changed_on_both_sides(),
        }
    }

    pub fn unpushed_default(&self) -> Option<CommitId> {
        (self.push_to.is_some() && self.unpushed > 0).then(|| self.default_commit.clone())
    }

    pub fn changed_on_both_sides(&self) -> Vec<String> {
        self.warning
            .as_ref()
            .map(|warning| warning.files.clone())
            .unwrap_or_default()
    }

    pub fn description(&self) -> String {
        self.sentences().join("\n")
    }

    pub fn reason(&self) -> String {
        shoal_text::cut_bytes(self.sentences().join(" "), crate::validate::MAX_REASON_LEN)
    }

    fn sentences(&self) -> Vec<String> {
        let (branch, default) = (&self.branch, &self.default_branch);
        let commits = count_commits(self.commits);
        let mut merge = match (self.method, self.message.as_deref()) {
            (MergeMethod::Squash, Some(message)) => format!(
                "Squash {branch} ({commits}) into {default} as \"{}\"",
                message_subject(message)
            ),
            (MergeMethod::Squash, None) => format!("Squash {branch} ({commits}) into {default}"),
            (MergeMethod::Rebase, _) => format!("Rebase {branch} ({commits}) onto {default}"),
            (MergeMethod::Merge, _) => format!("Merge {branch} ({commits}) into {default}"),
        };
        let mut unpushed = None;
        if let Some(push) = &self.push_to {
            let destination = push.destination(default);
            merge.push_str(&format!(", then push {default} to {destination}"));
            if self.unpushed > 0 {
                let (count, remote) = (count_commits(self.unpushed), push.remote_branch());
                unpushed = Some(format!(
                    "{default} has {count} that {remote} lacks, which the push publishes too."
                ));
            }
        }
        merge.push('.');
        let warning = self.warning.iter().map(|warning| format!("{warning}."));
        std::iter::once(merge)
            .chain(unpushed)
            .chain(warning)
            .collect()
    }
}

pub fn message_subject(message: &str) -> &str {
    message
        .trim_start()
        .lines()
        .next()
        .unwrap_or_default()
        .trim_end()
}

fn count_commits(count: u64) -> String {
    match count {
        1 => "1 commit".to_owned(),
        count => format!("{count} commits"),
    }
}

#[cfg(test)]
mod tests;

/// A merge of one worktree's work into another of its repository.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WorktreeMerge {
    pub worktree: WorktreeSelector,
    pub into: WorktreeSelector,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<MergeMethod>,
    /// A squash merge's commit message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MergedWorktree {
    pub worktree: WorktreeRef,
    pub into: WorktreeRef,
    pub branch: BranchName,
    pub into_branch: BranchName,
    pub method: MergeMethod,
    /// The commit `into` is at after the merge.
    pub commit: CommitId,
    /// The merged commits, each as its short ID and subject.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub commits: Vec<String>,
    /// Whether the merge moved the branch, which may hold the work already.
    pub updated: bool,
    pub fast_forward: bool,
    /// The uncommitted files that came over as uncommitted changes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub carried: Vec<String>,
}
