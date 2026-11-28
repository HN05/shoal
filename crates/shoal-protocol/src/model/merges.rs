//! How a space's work merges, and local merges and unmerges of workspace
//! branches into the default branch.
use super::{MergeWarning, Repository, Workspace};
use crate::forge::items::action::MergeMethod;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_refs::{BranchName, CommitId};
use std::path::PathBuf;

/// How `shoal merge` merges a space's work: through its one open PR on the
/// forge, or for a workspace without one, by merging its branch into the
/// default branch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "path", rename_all = "snake_case")]
pub enum MergePath {
    Pr {
        pr: crate::forge::items::reference::ItemRef,
    },
    Local,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PulledBranch {
    pub branch: BranchName,
    pub repository_id: RepositoryId,
    pub previous_commit: CommitId,
    pub commit: CommitId,
    pub updated: bool,
    /// Why a merge source was left as it is instead of refreshed.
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

/// A workspace branch merged into its repository's default branch.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MergedBranch {
    pub workspace_id: SpaceId,
    pub repository_id: RepositoryId,
    pub branch: BranchName,
    pub default_branch: BranchName,
    pub previous_commit: CommitId,
    pub commit: CommitId,
    pub method: MergeMethod,
    /// False when the default branch already contained the workspace branch.
    pub updated: bool,
    /// True when a merge fast-forwarded the default branch instead of
    /// making a merge commit.
    pub fast_forward: bool,
    /// How the default branch was refreshed from its upstream first.
    pub default_refresh: PulledBranch,
    /// The remote the default branch was pushed to after merging.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pushed_to: Option<String>,
}

/// A daemon-authorized merge, held under the repository Git gate.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MergePlan {
    pub workspace: Workspace,
    /// The workspace's branch, which merges.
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
    /// Where the default branch is pushed after the merge, if it is.
    pub push: Option<MergePush>,
}

/// A daemon-authorized unmerge, held under the repository Git gate: the
/// recorded merge of `branch` it undoes and the default branch it changes.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct UnmergePlan {
    pub workspace: Workspace,
    pub repo: Repository,
    pub default_branch: BranchName,
    /// The default branch's checkout, if it has one.
    pub checkout: Option<PathBuf>,
    /// The merge's record.
    pub merge: i64,
    pub branch: BranchName,
    /// The branch's commit that merged.
    pub source: CommitId,
    /// The default branch's commit before the merge, and after it.
    pub previous: CommitId,
    pub result: CommitId,
    /// The default branch's commit when the unmerge was planned: the
    /// merge's result when it is the latest merge, a later commit otherwise.
    pub tip: CommitId,
}

/// A merge undone: the default branch moved back from `previous_commit` to
/// `commit`, which no longer contains the branch's commits.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Unmerged {
    pub workspace_id: SpaceId,
    pub repository_id: RepositoryId,
    pub branch: BranchName,
    pub default_branch: BranchName,
    /// The branch's commit that had merged.
    pub source: CommitId,
    pub previous_commit: CommitId,
    pub commit: CommitId,
    /// The commits after the merge replayed onto the commit before it; none
    /// when it was the latest merge.
    pub replayed: u64,
    /// The branch was gone and was created again at `source`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub branch_recreated: bool,
}

/// The upstream a merge pushes the default branch to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MergePush {
    pub remote: String,
    /// The ref on `remote` that receives the default branch.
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

    /// The remote and its branch, as `origin/main`.
    pub fn remote_branch(&self) -> String {
        format!("{}/{}", self.remote, self.branch())
    }

    /// The remote's branch that receives the default branch.
    pub fn branch(&self) -> &str {
        self.reference
            .strip_prefix("refs/heads/")
            .unwrap_or(&self.reference)
    }
}

/// How a merge runs: by which method, whether it pushes, and the merge the
/// user confirmed.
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
    /// A squash merge's commit message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// What the user confirmed, which the merge must still be when it starts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirmed: Option<MergeConfirmation>,
}

/// The commits, method, push destination and warning a user confirmed for a
/// merge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MergeConfirmation {
    pub head: CommitId,
    pub method: MergeMethod,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// The local default branch's commit the merge goes onto.
    pub default_commit: CommitId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub push: Option<MergePush>,
    /// The sensitive files changed on both sides that the question named.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changed_on_both_sides: Vec<String>,
}

/// What merging a workspace branch into the default branch does, for the
/// user to confirm or approve before it happens.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MergePreview {
    pub workspace_id: SpaceId,
    pub branch: BranchName,
    /// The branch's commit that merges.
    pub head: CommitId,
    pub method: MergeMethod,
    /// A squash merge's commit message, which Git's otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    pub default_branch: BranchName,
    /// The local default branch's commit the merge goes onto.
    pub default_commit: CommitId,
    /// Commits of the branch that the default branch lacks.
    pub commits: u64,
    /// Where the default branch is pushed afterwards, if it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub push_to: Option<MergePush>,
    /// Commits of the default branch that its push destination lacks, which
    /// the push publishes too.
    #[serde(default)]
    pub unpushed: u64,
    /// The sensitive files the merge brings to a default branch that changed
    /// them too, as the last check of the branch's head found them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<MergeWarning>,
    /// Whether the merge asks its caller before it pushes: the user's that
    /// pushes where `[merge] confirm` is on, on the machine that merges.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub asks_before_push: bool,
}

impl MergePreview {
    /// The merge as the user confirms it.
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

    /// The default branch's commit when the push publishes commits of it
    /// besides the merge's.
    pub fn unpushed_default(&self) -> Option<CommitId> {
        (self.push_to.is_some() && self.unpushed > 0).then(|| self.default_commit.clone())
    }

    /// The sensitive files the warning names, if there is one.
    pub fn changed_on_both_sides(&self) -> Vec<String> {
        self.warning
            .as_ref()
            .map(|warning| warning.files.clone())
            .unwrap_or_default()
    }

    /// The merge, its method and direction and what follows it, one
    /// sentence a line: `Merge fix-login (3 commits) into main, then push
    /// main to origin.`
    pub fn description(&self) -> String {
        self.sentences().join("\n")
    }

    /// [`Self::description`] on one line, cut to fit an approval reason.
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

/// The first line of the commit message `message`.
pub fn message_subject(message: &str) -> &str {
    message
        .trim_start()
        .lines()
        .next()
        .unwrap_or_default()
        .trim_end()
}

/// `1 commit` or `3 commits`.
fn count_commits(count: u64) -> String {
    match count {
        1 => "1 commit".to_owned(),
        count => format!("{count} commits"),
    }
}

#[cfg(test)]
mod tests;
