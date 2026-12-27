use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::forge::items::{
    dependency::{IssueBlockers, blocker_lines},
    item::{Item, Opened},
    sub_issue::SubIssueList,
};
use shoal_protocol::model::Workspace;

#[derive(Debug, Default, Serialize, Deserialize, JsonSchema)]
pub struct IssueEdited {
    #[serde(flatten)]
    pub item: Option<Item>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blockers: Option<IssueBlockers>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sub_issues: Option<SubIssueList>,
}

impl std::fmt::Display for IssueEdited {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut lines = Vec::new();
        if let Some(item) = &self.item {
            lines.push(format!("Issue updated: {}", item.url));
        }
        if let Some(blockers) = &self.blockers {
            lines.push(format!("Blockers of {}:", blockers.issue));
            lines.extend(blocker_lines(&blockers.blockers));
        }
        if let Some(listed) = &self.sub_issues {
            lines.push(match listed.sub_issues.is_empty() {
                true => format!("{} has no sub-issues", listed.issue),
                false => format!("Sub-issues of {}:", listed.issue),
            });
            lines.extend((listed.sub_issues.iter()).map(|issue| format!("- {issue}")));
        }
        f.write_str(&lines.join("\n"))
    }
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub struct Revert {
    #[serde(flatten)]
    pub opened: Opened,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace: Option<Workspace>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Registered {
    pub registered: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relation: Option<shoal_protocol::model::Relation>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

crate::output::one_of! {
    #[expect(clippy::large_enum_variant, reason = "a command prints one of them once")]
    pub enum ItemOpened {
        Opened(crate::forge::items::item::Opened),
        Proposed(shoal_protocol::links::Proposed),
    }
}

crate::output::one_of! {
    #[expect(clippy::large_enum_variant, reason = "a command prints one of them once")]
    pub enum Reverted {
        Revert(Revert),
        Proposed(shoal_protocol::links::Proposed),
    }
}

crate::output::one_of! {
    #[expect(clippy::large_enum_variant, reason = "a command prints one of them once")]
    pub enum Linked {
        Registered(Registered),
        Thread(shoal_protocol::threads::Thread),
    }
}

crate::output::one_of! {
    pub enum Viewed {
        Urls(Vec<String>),
        Schemas(crate::output::schemas::PathSchemas),
        Labels(shoal_protocol::labels::Report),
        Watches(Vec<shoal_protocol::watches::SavedWatch>),
        Log(crate::forge::ci::checks::CheckLog),
        Live(crate::output::view::LiveChange),
        Views(crate::output::view::Views),
    }
}

impl From<shoal_protocol::threads::Thread> for Viewed {
    fn from(thread: shoal_protocol::threads::Thread) -> Self {
        Self::Views(vec![thread.into()].into())
    }
}

impl From<shoal_protocol::reviews::Review> for Viewed {
    fn from(review: shoal_protocol::reviews::Review) -> Self {
        Self::Views(vec![review.into()].into())
    }
}

/// A space's session section, with what this machine finds of its
/// sessions: their terminal sessions and transcripts.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct SessionView {
    pub section: shoal_selectors::Section,
    #[serde(flatten)]
    pub sessions: shoal_protocol::sections::Sessions,
    /// Where its agents' terminals opened.
    pub places: Vec<shoal_protocol::sessions::Origin>,
    pub terminal_sessions: Vec<shoal_protocol::sessions::TerminalSession>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal_sessions_error: Option<String>,
    pub transcripts: Vec<shoal_protocol::transcripts::Transcript>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transcripts_error: Option<String>,
}

crate::output::one_of! {
    #[expect(clippy::large_enum_variant, reason = "a command prints one of them once")]
    pub enum Watched {
        Updates(shoal_protocol::links::Updates),
        Review(shoal_protocol::reviews::Review),
        Saved(Vec<shoal_protocol::watches::SavedWatch>),
    }
}

crate::output::one_of! {
    pub enum Merged {
        Pr(shoal_protocol::links::pull_merge::PullMerge),
        Branch(shoal_protocol::model::MergedBranch),
        Worktree(Box<shoal_protocol::model::MergedWorktree>),
    }
}

#[cfg(test)]
mod tests;
