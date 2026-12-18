//! The review activity of a PR that the review sync of the workspace
//! owning the PR delivers, which the workspace's poll leaves out, as
//! `docs/design/reviews.md` describes it.
use std::collections::BTreeSet;

use shoal_forge_types::{items::action::same_user, numbers::CommentId};

use super::{Entry, Snapshot, comments::recorded};

/// The part of a PR's reviews that a comment entry records.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReviewPart {
    /// A submitted review, which the import delivers when it first appears.
    Review,
    /// A line comment in the forge thread whose first comment is `thread`.
    Line { thread: CommentId, opens: bool },
}

impl ReviewPart {
    /// The line comment `comment` in the forge thread whose first comment
    /// is `thread`.
    pub(crate) fn line(comment: u64, thread: u64) -> Self {
        Self::Line {
            thread: CommentId::new(thread),
            opens: comment == thread,
        }
    }
}

/// What the review sync delivers to the workspace that imports a PR's
/// reviews.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewSync {
    /// The login Shoal posts as, whose reviews the import leaves out.
    pub agent: String,
    /// The first comments of the forge threads linked to findings.
    pub linked: BTreeSet<CommentId>,
}

impl ReviewSync {
    /// Whether the sync delivers `entry`'s reading, which is `new` or an
    /// edit: a review by anyone but the agent account, which the import
    /// delivers, and a comment in a thread linked to a finding, or one that
    /// opens a thread in such a review, which the import links. GitLab's and
    /// Bitbucket's verdicts have no time, so the import skips one a person
    /// gives again, and the poll reports each.
    fn delivers(&self, entry: &Entry, new: bool) -> bool {
        let others = !same_user(&entry.author, &self.agent);
        match entry.part {
            None => false,
            Some(ReviewPart::Review) => new && others,
            Some(ReviewPart::Line { thread, opens }) => {
                new && (self.linked.contains(&thread) || (opens && others))
            }
        }
    }
}

impl Snapshot {
    /// Take each reading of `next` that `sync` delivers as seen, so no
    /// change reports it.
    pub fn adopt_synced(&mut self, next: &Self, sync: &ReviewSync) {
        for (key, entry) in &next.comments {
            let seen = recorded(&self.comments, key);
            let new = seen.is_none();
            let changed = seen.is_none_or(|seen| seen.fingerprint != entry.fingerprint);
            if changed && entry.recorded() && sync.delivers(entry, new) {
                self.comments.insert(key.clone(), entry.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests;
