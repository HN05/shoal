use anyhow::{Result, bail};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_forge_types::items::reference::ItemRef;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::Actor;
use shoal_store::kinds::{Index, OnRemove, Reference};
use shoal_store::{Key, State, Write};

shoal_store::stored_record! {
    pub(crate) IssueKind(StoredIssue) kind space_issue {
        const REFERENCES: &'static [Reference<StoredIssue>] = &[Reference::kind::<shoal_store::space_records::SpaceKind>("space",
            |issue| Some(Key::new(issue.space_id.as_str())),
            OnRemove::Cascade,
        )];
        const INDEXES: &'static [Index<StoredIssue>] = &[BY_SPACE, BY_URL];

        fn key(issue: &StoredIssue) -> Key {
            key(&issue.space_id, &issue.url)
        }

        fn space(issue: &StoredIssue) -> Option<SpaceId> {
            Some(issue.space_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = IssueWriter;
    samples = tests::issues();
}

const BY_SPACE: Index<StoredIssue> = Index {
    name: "by_space",
    key: |issue| Some(Key::new(issue.space_id.as_str())),
};

const BY_URL: Index<StoredIssue> = Index {
    name: "by_url",
    key: |issue| Some(Key::new(issue.url.as_str())),
};

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredIssue {
    space_id: SpaceId,
    url: String,
    position: u64,
    #[serde(flatten)]
    details: Details,
}

fn key(id: &SpaceId, url: &str) -> Key {
    Key::of(&[id.as_str(), url])
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Details {
    pub title: Option<String>,
    pub error: Option<String>,
    pub assignee: Option<String>,
    /// Kept while the space's agent works the issue.
    pub linked_by: Option<Actor>,
}

impl Details {
    pub fn assigned(title: Option<String>, assigner: Actor) -> Self {
        Self {
            title,
            linked_by: Some(assigner),
            ..Self::default()
        }
    }

    /// An agent's assignment stays the agent's.
    pub fn reassigned(self, title: Option<String>, assigner: Actor) -> Self {
        Self {
            title: title.or(self.title),
            linked_by: match assigner {
                Actor::Agent => Some(Actor::Agent),
                Actor::User => self.linked_by,
            },
            ..self
        }
    }
}

pub struct Linked<K> {
    pub key: K,
    pub details: Details,
}

pub fn of_space(state: &State, id: &SpaceId) -> Result<Vec<Linked<ItemRef>>> {
    let issues = state.find::<IssueKind>(&BY_SPACE, &Key::new(id.as_str()));
    (in_order(issues).into_iter())
        .map(|issue| {
            Ok(Linked {
                key: issue.url.parse()?,
                details: issue.details.clone(),
            })
        })
        .collect()
}

pub fn of_issue(state: &State, url: &str) -> Vec<Linked<SpaceId>> {
    let issues = state.find::<IssueKind>(&BY_URL, &Key::new(url));
    (in_order(issues).into_iter())
        .map(|issue| Linked {
            key: issue.space_id.clone(),
            details: issue.details.clone(),
        })
        .collect()
}

fn in_order<'s>(issues: impl Iterator<Item = &'s StoredIssue>) -> Vec<&'s StoredIssue> {
    let mut issues: Vec<_> = issues.collect();
    issues.sort_by_key(|issue| issue.position);
    issues
}

pub fn get(state: &State, id: &SpaceId, url: &str) -> Option<Details> {
    let issue = state.get::<IssueKind>(&key(id, url))?;
    Some(issue.details.clone())
}

pub fn all(state: &State) -> impl Iterator<Item = (&SpaceId, &str)> {
    (state.all::<IssueKind>()).map(|issue| (&issue.space_id, issue.url.as_str()))
}

pub fn links_any(state: &State, id: &SpaceId) -> bool {
    (state.find::<IssueKind>(&BY_SPACE, &Key::new(id.as_str())))
        .next()
        .is_some()
}

pub fn link(tx: &Write<'_>, id: &SpaceId, url: &str) -> bool {
    let state = tx.state();
    if state.get::<IssueKind>(&key(id, url)).is_some() {
        return false;
    }
    let last = state.all::<IssueKind>().map(|issue| issue.position).max();
    let issue = StoredIssue {
        space_id: id.clone(),
        url: url.to_owned(),
        position: last.map_or(0, |last| last + 1),
        details: Details::default(),
    };
    tx.put(&IssueWriter::new(), issue);
    true
}

pub fn keep(tx: &Write<'_>, id: &SpaceId, url: &str, details: Details) -> Result<()> {
    let Some(issue) = tx.state().get::<IssueKind>(&key(id, url)).cloned() else {
        bail!("{id} does not link {url} as assigned");
    };
    tx.put(&IssueWriter::new(), StoredIssue { details, ..issue });
    Ok(())
}

pub fn amend(tx: &Write<'_>, id: &SpaceId, url: &str, change: impl FnOnce(&mut Details)) -> bool {
    let Some(mut issue) = tx.state().get::<IssueKind>(&key(id, url)).cloned() else {
        return false;
    };
    change(&mut issue.details);
    tx.put(&IssueWriter::new(), issue);
    true
}

pub fn unlink(tx: &Write<'_>, id: &SpaceId, url: &str) {
    tx.remove(&IssueWriter::new(), &key(id, url));
}

#[cfg(test)]
mod tests;
