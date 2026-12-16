use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::forge::items::{
    dependency::{IssueBlockers, blocker_lines},
    item::{Item, Opened},
};
use shoal_protocol::model::Workspace;

#[derive(Debug, Default, Serialize, Deserialize, JsonSchema)]
pub struct IssueEdited {
    #[serde(flatten)]
    pub item: Option<Item>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blockers: Option<IssueBlockers>,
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
        Labels(shoal_protocol::labels::Report),
        Items(Vec<crate::output::view::Shown>),
        Urls(Vec<String>),
        Log(crate::forge::ci::checks::CheckLog),
        Run(crate::forge::ci::run_view::RunView),
        Thread(shoal_protocol::threads::Thread),
        Review(shoal_protocol::reviews::Review),
        Overview(shoal_protocol::sections::Overview),
        Section(shoal_protocol::sections::Content),
    }
}

crate::output::one_of! {
    #[expect(clippy::large_enum_variant, reason = "a command prints one of them once")]
    pub enum Watched {
        Updates(shoal_protocol::links::Updates),
        Review(shoal_protocol::reviews::Review),
    }
}

crate::output::one_of! {
    pub enum Merged {
        Item(crate::forge::items::item::Item),
        Branch(shoal_protocol::model::MergedBranch),
    }
}

#[cfg(test)]
mod tests;
