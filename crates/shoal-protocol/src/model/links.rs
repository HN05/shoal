use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

use super::Actor;
use crate::forge::items::{link::LinkKind, reference::ItemRef};

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq, JsonSchema)]
pub struct SpaceLinks {
    pub issues: Vec<LinkedItem>,
    pub prs: Vec<LinkedItem>,
    pub opened: Vec<LinkedItem>,
    pub related: Vec<LinkedItem>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subject: Option<ItemRef>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub assignees: Vec<IssueAssignee>,
}

/// The forge assignee an assigned issue stands for: the user's own login,
/// with whether Shoal added it, or the agent account. Shoal takes back a
/// login it added once no space links the issue.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, JsonSchema)]
pub struct IssueAssignee {
    pub url: ItemRef,
    pub account: Actor,
    pub added: bool,
}

impl SpaceLinks {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// The links a copy of the space keeps: its issues, without the PRs and
    /// CI runs of the original's branch, or the original's assignees, which
    /// the copy's own links assign again.
    pub fn copied(self) -> Self {
        let issues = |items: Vec<LinkedItem>| {
            items
                .into_iter()
                .filter(|item| item.kind() == LinkKind::Issue)
                .collect()
        };
        Self {
            prs: Vec::new(),
            opened: issues(self.opened),
            subject: None,
            related: issues(self.related),
            assignees: Vec::new(),
            ..self
        }
    }

    pub fn issue(&self) -> Option<&LinkedItem> {
        self.issues.first()
    }

    pub fn issue_title(&self) -> Option<&str> {
        self.issue()?.title.as_deref()
    }

    pub fn relations(&self) -> Vec<(Relation, LinkedItem)> {
        let assigned =
            (self.issues.iter().chain(&self.prs).cloned()).map(|item| (Relation::Assigned, item));
        let opened = (self.opened.iter().cloned()).map(|item| (Relation::Opened, item));
        let related = (self.related.iter().cloned()).map(|item| (Relation::Related, item));
        assigned.chain(opened).chain(related).collect()
    }

    pub fn relations_of(&self, linked: &ItemRef) -> Vec<Relation> {
        (self.relations().into_iter())
            .filter(|(_, item)| item.url == *linked)
            .map(|(relation, _)| relation)
            .collect()
    }

    pub fn items(&self) -> Vec<LinkedItem> {
        (self.relations().into_iter())
            .map(|(_, item)| item)
            .collect()
    }

    pub fn owned(&self) -> Vec<OwnedItem> {
        (self.relations().into_iter())
            .filter_map(|(relation, item)| {
                Some(OwnedItem {
                    url: item.url,
                    role: ItemRole::of(relation)?,
                })
            })
            .collect()
    }
}

shoal_states::states!(
    Relation: ValueEnum {
        Assigned => "assigned",
        Opened => "opened",
        Related => "related",
    }
);

shoal_states::states!(
    /// Spaces sort by it in declaration order.
    #[derive(PartialOrd, Ord)]
    ItemRole: Variants {
        Assigned => "assigned",
        Opened => "opened",
    }
);

impl ItemRole {
    pub fn of(relation: Relation) -> Option<Self> {
        match relation {
            Relation::Assigned => Some(Self::Assigned),
            Relation::Opened => Some(Self::Opened),
            Relation::Related => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct OwnedItem {
    pub url: ItemRef,
    pub role: ItemRole,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, JsonSchema)]
#[serde(into = "LinkedFields", try_from = "LinkedFields")]
pub struct LinkedItem {
    pub url: ItemRef,
    pub title: Option<String>,
}

impl LinkedItem {
    pub fn kind(&self) -> LinkKind {
        self.url.kind()
    }

    pub fn in_repository(&self, remote: &str) -> bool {
        self.url.in_remote(remote)
    }
}

#[derive(Serialize, Deserialize, JsonSchema)]
struct LinkedFields {
    kind: LinkKind,
    url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    title: Option<String>,
}

impl From<LinkedItem> for LinkedFields {
    fn from(item: LinkedItem) -> Self {
        Self {
            kind: item.kind(),
            url: item.url.to_string(),
            title: item.title,
        }
    }
}

impl TryFrom<LinkedFields> for LinkedItem {
    type Error = anyhow::Error;

    fn try_from(fields: LinkedFields) -> anyhow::Result<Self> {
        Ok(Self {
            url: ItemRef::parse_kind(fields.kind, &fields.url)?,
            title: fields.title,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Selected {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<PathBuf>,
    pub items: Vec<SelectedItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SelectedItem {
    pub url: ItemRef,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub relations: Vec<Relation>,
}

impl SelectedItem {
    pub fn kind(&self) -> LinkKind {
        self.url.kind()
    }
}

impl Selected {
    /// The kind of the selected item numbered `number` in the repository
    /// `remote` names, when one is selected; an issue and a PR that share the
    /// number are ambiguous.
    pub fn kind_of(&self, remote: &str, number: u64) -> anyhow::Result<Option<LinkKind>> {
        // A number alone never names a run.
        let mut kinds = self
            .items
            .iter()
            .filter(|item| item.kind().item().is_some())
            .filter(|item| item.url.number().get() == number && item.url.in_remote(remote))
            .map(SelectedItem::kind);
        let kind = kinds.next();
        anyhow::ensure!(
            kinds.all(|other| Some(other) == kind),
            "{} and {} are both linked; name one of them",
            LinkKind::Issue.selector(number),
            LinkKind::Pr.selector(number)
        );
        Ok(kind)
    }
}

#[cfg(test)]
mod tests;
