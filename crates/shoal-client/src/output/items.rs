//! What issue and PR commands print, and what linking one does.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{forge::items::item::Opened, output::outputs};
use shoal_protocol::model::Workspace;

/// A revert and, when Git made it, the workspace its branch is in.
#[derive(Serialize, Deserialize, JsonSchema)]
pub struct Revert {
    #[serde(flatten)]
    pub opened: Opened,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace: Option<Workspace>,
}

/// Whether an item is linked, and how, with what assigning or unassigning
/// an issue on the forge warned of.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Registered {
    pub registered: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relation: Option<shoal_protocol::model::Relation>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

crate::output::one_of! {
    /// What `shoal pr open` and `shoal issue open` print: the item opened, or
    /// the approval its opening waits for.
    pub enum ItemOpened {
        Opened(crate::forge::items::item::Opened),
        Proposed(shoal_protocol::links::Proposed),
    }
}

crate::output::one_of! {
    /// What `shoal pr revert` prints: the revert opened, or the approval its
    /// opening waits for.
    #[expect(clippy::large_enum_variant, reason = "a command prints one of them once")]
    pub enum Reverted {
        Revert(Revert),
        Proposed(shoal_protocol::links::Proposed),
    }
}

crate::output::one_of! {
    /// What `shoal link` and `unlink` print: the items linked or unlinked, or
    /// the thread.
    #[expect(clippy::large_enum_variant, reason = "a command prints one of them once")]
    pub enum Linked {
        Registered(Registered),
        Thread(shoal_protocol::threads::Thread),
    }
}

crate::output::one_of! {
    /// What `shoal view` prints: the linked items, a run, a check's log, the
    /// URLs it opens, a thread or a review.
    pub enum Viewed {
        Items(Vec<crate::output::view::Shown>),
        Urls(Vec<String>),
        Log(crate::forge::ci::checks::CheckLog),
        Run(crate::forge::ci::run_view::RunView),
        Thread(shoal_protocol::threads::Thread),
        Review(shoal_protocol::reviews::Review),
    }
}

crate::output::one_of! {
    /// What `shoal watch` prints: the items' updates, or the review that ended.
    #[expect(clippy::large_enum_variant, reason = "a command prints one of them once")]
    pub enum Watched {
        Updates(shoal_protocol::links::Updates),
        Review(shoal_protocol::reviews::Review),
    }
}

crate::output::one_of! {
    /// What `shoal merge` prints: the PR it merged or acted on, or the branch
    /// it merged locally.
    pub enum Merged {
        Item(crate::forge::items::item::Item),
        Branch(shoal_protocol::model::MergedBranch),
    }
}

outputs!(Revert, Registered);
