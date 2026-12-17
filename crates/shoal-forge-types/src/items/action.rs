use anyhow::{Result, ensure};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_refs::{BranchName, CommitId};
use shoal_states::states;

use crate::items::attach::Attachment;
use crate::items::change::ItemChange;
use crate::items::comment::CommentEdit;
use crate::items::reaction::ReactionChange;
use crate::items::review::NewReview;
use crate::items::review::ReviewVerdict;
use crate::{
    capability::Capability,
    items::{item::Item, link::ItemKind},
    numbers::CommentId,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Action {
    Edit(Box<Edit>),
    Comment {
        body: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        attachments: Vec<Attachment>,
    },
    EditComment(CommentEdit),
    Close,
    Reopen,
    /// The forge refuses the merge when the PR's head moved from `head`.
    Merge {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        method: Option<MergeMethod>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<String>,
        delete_branch: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        head: Option<CommitId>,
    },
    AutoMerge {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        method: Option<MergeMethod>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<String>,
        delete_branch: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        head: Option<CommitId>,
    },
    CancelAutoMerge,
    Update {
        method: UpdateMethod,
    },
    Thread(ThreadChange),
    Review(NewReview),
    React(ReactionChange),
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Edit {
    pub title: Option<String>,
    pub body: Option<String>,
    pub base: Option<BranchName>,
    pub add_labels: Vec<String>,
    pub remove_labels: Vec<String>,
    pub add_reviewers: Vec<String>,
    pub remove_reviewers: Vec<String>,
    pub add_assignees: Vec<String>,
    pub remove_assignees: Vec<String>,
    pub milestone: Option<MilestoneChange>,
    pub draft: Option<bool>,
    pub attachments: Vec<Attachment>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MilestoneChange {
    Set(String),
    Clear,
}

impl Edit {
    pub fn rewrites_body(&self) -> bool {
        self.body.is_some() || !self.attachments.is_empty()
    }

    pub fn assigns(&self) -> bool {
        !self.add_assignees.is_empty() || !self.remove_assignees.is_empty()
    }

    pub fn assignees_after(&self, current: &[String]) -> Vec<String> {
        changed_set(current, &self.add_assignees, &self.remove_assignees)
    }

    pub fn milestone_title(&self) -> Option<&str> {
        match &self.milestone {
            Some(MilestoneChange::Set(title)) => Some(title),
            _ => None,
        }
    }

    pub fn ensure_milestone_applied(&self, item: &Item) -> Result<()> {
        let applied = match &self.milestone {
            None => return Ok(()),
            Some(MilestoneChange::Set(title)) => item.milestone.as_ref() == Some(title),
            Some(MilestoneChange::Clear) => item.milestone.is_none(),
        };
        if applied {
            return Ok(());
        }
        let change = match self.milestone_title() {
            Some(title) => format!("set the milestone {title}"),
            None => "clear the milestone".to_owned(),
        };
        let has = match &item.milestone {
            Some(title) => format!("the milestone {title}"),
            None => "no milestone".to_owned(),
        };
        anyhow::bail!(
            "the forge did not {change} on {}, which has {has}",
            item.selector()
        )
    }
}

pub fn changed_set(current: &[String], added: &[String], removed: &[String]) -> Vec<String> {
    let names = |set: &[String], name: &str| set.iter().any(|has| same_user(has, name));
    let mut set: Vec<String> = current
        .iter()
        .filter(|name| !names(removed, name))
        .cloned()
        .collect();
    for name in added {
        if !names(&set, name) {
            set.push(name.clone());
        }
    }
    set
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadChange {
    pub thread: ThreadTarget,
    pub reply: Option<String>,
    pub resolve: Option<bool>,
}

/// A review thread, by a post of the PR in it or by one of its comments.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ThreadTarget {
    /// The post a person names, numbered as
    /// [`Details::number_posts`](crate::activity::view::Details::number_posts) does.
    Post(u32),
    /// A comment Shoal recorded by its forge ID, such as a published
    /// finding's first comment.
    Comment(CommentId),
}

states!(MergeMethod: ValueEnum {
    Merge => "merge",
    Rebase => "rebase",
    Squash => "squash",
});

states!(UpdateMethod: ValueEnum {
    Merge => "merge",
    Rebase => "rebase",
});

impl MergeMethod {
    pub fn capability(self) -> Capability {
        match self {
            Self::Merge => Capability::MergeCommit,
            Self::Rebase => Capability::RebaseMerge,
            Self::Squash => Capability::SquashMerge,
        }
    }
}

impl UpdateMethod {
    pub fn capability(self) -> Capability {
        match self {
            Self::Merge => Capability::UpdateByMerge,
            Self::Rebase => Capability::UpdateByRebase,
        }
    }
}

impl Action {
    pub fn edit(edit: Edit) -> Self {
        Self::Edit(Box::new(edit))
    }

    pub fn verb(&self) -> String {
        self.name().verb()
    }

    pub fn name(&self) -> ItemChange {
        match self {
            Self::Edit(_) => ItemChange::Edit,
            Self::Comment { .. } => ItemChange::Comment,
            Self::EditComment(_) => ItemChange::EditComment,
            Self::Close => ItemChange::Close,
            Self::Reopen => ItemChange::Reopen,
            Self::Merge { .. } => ItemChange::Merge,
            Self::AutoMerge { .. } => ItemChange::AutoMerge,
            Self::CancelAutoMerge => ItemChange::CancelAutoMerge,
            Self::Update { .. } => ItemChange::Update,
            Self::Thread(change) => match change.resolve {
                Some(true) => ItemChange::Resolve,
                Some(false) => ItemChange::Unresolve,
                None => ItemChange::Reply,
            },
            Self::Review(review) => match review.verdict {
                ReviewVerdict::Comment => ItemChange::Review,
                ReviewVerdict::Approve => ItemChange::Approve,
                ReviewVerdict::RequestChanges => ItemChange::RequestChanges,
            },
            Self::React(change) if change.remove => ItemChange::Unreact,
            Self::React(_) => ItemChange::React,
        }
    }

    pub fn merges(&self) -> bool {
        matches!(self, Self::Merge { .. } | Self::AutoMerge { .. })
    }

    pub fn merge_head(&self) -> Option<&CommitId> {
        match self {
            Self::Merge { head, .. } | Self::AutoMerge { head, .. } => head.as_ref(),
            _ => None,
        }
    }

    pub fn bind_merge_head(&mut self, read: CommitId) {
        if let Self::Merge { head, .. } | Self::AutoMerge { head, .. } = self {
            head.get_or_insert(read);
        }
    }

    pub fn default_merge_method(&mut self, configured: MergeMethod) {
        if let Self::Merge { method, .. } | Self::AutoMerge { method, .. } = self {
            method.get_or_insert(configured);
        }
    }

    pub fn attachments(&self) -> &[Attachment] {
        match self {
            Self::Edit(edit) => &edit.attachments,
            Self::Comment { attachments, .. } => attachments,
            Self::EditComment(edit) => &edit.attachments,
            _ => &[],
        }
    }

    pub fn needs(&self, kind: ItemKind) -> Vec<Capability> {
        match self {
            Self::Edit(edit) => {
                let labels = (!edit.add_labels.is_empty() || !edit.remove_labels.is_empty())
                    .then_some(Capability::Labels);
                let assignees = edit.assigns().then_some(kind.assignees_capability());
                let milestone = edit
                    .milestone
                    .as_ref()
                    .map(|_| kind.milestones_capability());
                let draft = edit.draft.map(|_| Capability::DraftPrs);
                labels
                    .into_iter()
                    .chain(assignees)
                    .chain(milestone)
                    .chain(draft)
                    .collect()
            }
            Self::Reopen if kind == ItemKind::Pr => vec![Capability::ReopenPrs],
            Self::Merge { method, .. } => method.map(MergeMethod::capability).into_iter().collect(),
            Self::AutoMerge { method, .. } => std::iter::once(Capability::AutoMerge)
                .chain(method.map(MergeMethod::capability))
                .collect(),
            Self::CancelAutoMerge => vec![Capability::AutoMerge],
            Self::Update { method } => vec![method.capability()],
            Self::Thread(change) if change.resolve.is_some() => vec![Capability::ResolveThreads],
            Self::Review(review) => {
                let lines = (!review.comments.is_empty()).then_some(Capability::LineComments);
                let verdict = match review.verdict {
                    ReviewVerdict::Comment => None,
                    ReviewVerdict::Approve => Some(Capability::ApprovePrs),
                    ReviewVerdict::RequestChanges => Some(Capability::RequestChanges),
                };
                lines.into_iter().chain(verdict).collect()
            }
            Self::React(_) => vec![Capability::Reactions],
            _ => Vec::new(),
        }
    }

    pub fn validate(&self, kind: ItemKind) -> Result<()> {
        let pr_only = |what: &str| -> Result<()> {
            ensure!(kind == ItemKind::Pr, "issues have no {what}");
            Ok(())
        };
        match self {
            Self::Edit(edit) => {
                ensure!(
                    **edit != Edit::default(),
                    "nothing to change; pass a new title, description, attachment, base, label, reviewer, assignee, milestone or draft state"
                );
                if edit.base.is_some() {
                    pr_only("base branch")?;
                }
                if !edit.add_reviewers.is_empty() || !edit.remove_reviewers.is_empty() {
                    pr_only("reviewers")?;
                }
                if edit.draft.is_some() {
                    pr_only("draft state")?;
                }
            }
            Self::Comment { body, attachments } => ensure!(
                !body.trim().is_empty() || !attachments.is_empty(),
                "the comment is empty"
            ),
            Self::EditComment(edit) => edit.validate()?,
            Self::Merge { message, .. } | Self::AutoMerge { message, .. } => {
                pr_only("merge")?;
                if let Some(message) = message {
                    ensure!(!message.trim().is_empty(), "the merge message is empty");
                }
            }
            Self::CancelAutoMerge => pr_only("merge")?,
            Self::Update { .. } => pr_only("branch to update")?,
            Self::Thread(change) => {
                pr_only("review threads")?;
                ensure!(
                    change.reply.is_some() || change.resolve.is_some(),
                    "nothing to change; pass a reply or a resolution"
                );
                if let Some(reply) = &change.reply {
                    ensure!(!reply.trim().is_empty(), "the reply is empty");
                }
            }
            Self::Review(review) => {
                pr_only("reviews")?;
                review.validate()?;
            }
            Self::React(change) => change.validate()?,
            Self::Close | Self::Reopen => {}
        }
        Ok(())
    }

    /// A forge can leave out an unknown label, one of two exclusive ones, or an
    /// assignee it cannot assign, without an error.
    pub fn ensure_applied(&self, item: &Item, fold_case: bool) -> Result<()> {
        let Self::Edit(edit) = self else {
            return Ok(());
        };
        let labels = [("add", &edit.add_labels), ("remove", &edit.remove_labels)];
        ensure_set_applied(item, "labels", &item.labels, labels, |name, label| {
            same_label(name, label, fold_case)
        })?;
        let assignees = [
            ("assign", &edit.add_assignees),
            ("unassign", &edit.remove_assignees),
        ];
        ensure_set_applied(item, "assignees", &item.assignees, assignees, same_user)?;
        edit.ensure_milestone_applied(item)
    }

    pub fn unadded_labels(&self, item: &Item, fold_case: bool) -> Vec<&str> {
        let Self::Edit(edit) = self else {
            return Vec::new();
        };
        edit.add_labels
            .iter()
            .map(String::as_str)
            .filter(|added| {
                !item
                    .labels
                    .iter()
                    .any(|has| same_label(has, added, fold_case))
            })
            .collect()
    }
}

/// Logins and account IDs name the same user whatever their case.
pub fn same_user(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

pub fn same_label(a: &str, b: &str, fold_case: bool) -> bool {
    a == b || (fold_case && a.eq_ignore_ascii_case(b))
}

fn listing(noun: &str, names: &[String]) -> String {
    match names {
        [] => format!("no {noun}"),
        names => format!("the {noun} {}", names.join(", ")),
    }
}

fn ensure_set_applied(
    item: &Item,
    noun: &str,
    set: &[String],
    changes: [(&str, &Vec<String>); 2],
    same: impl Fn(&str, &str) -> bool,
) -> Result<()> {
    let [(add, added), (remove, removed)] = changes;
    let problems: Vec<_> = [(add, added, true), (remove, removed, false)]
        .into_iter()
        .filter_map(|(verb, names, added)| {
            let names: Vec<_> = names
                .iter()
                .map(String::as_str)
                .filter(|name| set.iter().any(|has| same(has, name)) != added)
                .collect();
            (!names.is_empty()).then(|| format!("did not {verb} {}", names.join(", ")))
        })
        .collect();
    if problems.is_empty() {
        return Ok(());
    }
    anyhow::bail!(
        "the forge {} on {}, which has {}",
        problems.join(" and "),
        item.selector(),
        listing(noun, set)
    )
}

#[cfg(test)]
mod tests;
