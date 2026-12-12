use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::forge::items::{
    dependency::{BlockerChange, IssueBlocker, IssueBlockers},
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

pub fn blocker_lines(blockers: &[IssueBlocker]) -> Vec<String> {
    (blockers.iter())
        .map(|changed| format!("- {}: {}", changed.blocker, done(&changed.change)))
        .collect()
}

fn done(change: &BlockerChange) -> String {
    match change {
        BlockerChange::Dependency => "recorded as a dependency".to_owned(),
        BlockerChange::Existing => "already recorded as a dependency".to_owned(),
        BlockerChange::Line { reason } => {
            format!("listed in the Blocked by section, since {reason}")
        }
        BlockerChange::Removed {
            dependency: false,
            line: false,
        } => "not recorded as a blocker".to_owned(),
        BlockerChange::Removed { dependency, line } => {
            let removed = match (dependency, line) {
                (true, true) => "dependency and line",
                (true, false) => "dependency",
                (false, _) => "line",
            };
            format!("removed its {removed}")
        }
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
