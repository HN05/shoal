//! A pooled start's issues refer to no space, since the pool's record is
//! the start's only record. The pool's transactions keep them in step with
//! it.
mod settling;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_forge_types::items::reference::ItemRef;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{hub::pool::CarriedLogin, repository::OriginKey};
use shoal_store::kinds::Index;
use shoal_store::{Key, State, Write};

use super::{
    assignees::{Dropped, record_assignment, shoal_assignments, take_assignment},
    details,
};

shoal_store::stored_record! {
    pub(crate) PooledIssueKind(StoredPooledIssue) kind pooled_issues {
        const INDEXES: &'static [Index<StoredPooledIssue>] = &[BY_SPACE, BY_URL];

        fn key(issue: &StoredPooledIssue) -> Key {
            key(&issue.space_id, &issue.url)
        }
    }
    schema = crate::SCHEMA;
    writer = PooledIssueWriter;
    samples = tests::issues();
}

const BY_SPACE: Index<StoredPooledIssue> = Index {
    name: "by_space",
    key: |issue| Some(Key::new(issue.space_id.as_str())),
};

const BY_URL: Index<StoredPooledIssue> = Index {
    name: "by_url",
    key: |issue| Some(Key::new(issue.url.as_str())),
};

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredPooledIssue {
    space_id: SpaceId,
    url: String,
    /// The key machines match repositories by, whose config here settles the
    /// start's assignees.
    origin: Option<OriginKey>,
    assignee: Option<String>,
    /// The hub's grant carries the user's logins Shoal added, so Shoal adds
    /// none from then on.
    granted: bool,
}

fn key(id: &SpaceId, url: &str) -> Key {
    Key::of(&[id.as_str(), url])
}

#[derive(Debug, Clone)]
pub struct Left {
    pub dropped: Vec<Dropped>,
    pub issues: Vec<ItemRef>,
    pub origin: Option<OriginKey>,
}

pub fn pool(tx: &Write<'_>, space: &SpaceId, issues: &[ItemRef], origin: Option<&OriginKey>) {
    for url in issues {
        if tx
            .state()
            .get::<PooledIssueKind>(&key(space, url.url()))
            .is_some()
        {
            continue;
        }
        let issue = StoredPooledIssue {
            space_id: space.clone(),
            url: url.url().to_owned(),
            origin: origin.cloned(),
            assignee: None,
            granted: false,
        };
        tx.put(&PooledIssueWriter::new(), issue);
    }
}

pub fn grant(tx: &Write<'_>, space: &SpaceId) -> Vec<CarriedLogin> {
    let issues = of_space(&tx.state(), space);
    let urls: Vec<ItemRef> = (issues.iter())
        .filter_map(|issue| issue.url.parse().ok())
        .collect();
    let added = shoal_assignments(&tx.state(), &urls.iter().collect::<Vec<_>>());
    let mut carried = Vec::new();
    for issue in issues {
        let added = (issue.assignee.clone())
            .filter(|login| added.contains(&(issue.url.clone(), login.to_lowercase())));
        if let (Some(login), Ok(url)) = (added, issue.url.parse()) {
            carried.push(CarriedLogin { url, login });
        }
        let granted = StoredPooledIssue {
            granted: true,
            ..issue
        };
        tx.put(&PooledIssueWriter::new(), granted);
    }
    carried
}

pub fn hand_over(tx: &Write<'_>, space: &SpaceId) {
    let removed = remove(tx, space);
    let issues: Vec<ItemRef> = (removed.iter())
        .filter_map(|issue| issue.url.parse().ok())
        .collect();
    super::agents::hand_over_agent(tx, &issues);
    for issue in removed {
        if let Some(login) = &issue.assignee {
            take_assignment(tx, &issue.url, login);
        }
    }
}

/// Returns the logins the space does not stand for, as when the user
/// unlinked the issue meanwhile, to release.
pub fn take_on(tx: &Write<'_>, id: &SpaceId, carried: &[CarriedLogin]) -> Vec<Dropped> {
    let mut dropped = Vec::new();
    for CarriedLogin { url, login } in carried {
        let mut stands_for = false;
        details::amend(tx, id, url.url(), |details| {
            let assignee = details.assignee.get_or_insert_with(|| login.clone());
            stands_for = assignee.eq_ignore_ascii_case(login);
        });
        if stands_for {
            record_assignment(tx, url.url(), login);
        } else {
            dropped.push(unowned(tx, url.url(), login));
        }
    }
    dropped
}

pub fn leave(tx: &Write<'_>, space: &SpaceId) -> Left {
    let removed = remove(tx, space);
    let origin = removed.first().and_then(|issue| issue.origin.clone());
    let dropped = (removed.iter())
        .filter_map(|issue| {
            Some(Dropped {
                url: issue.url.clone(),
                login: issue.assignee.clone()?,
            })
        })
        .collect();
    let issues = (removed.iter())
        .filter_map(|issue| issue.url.parse().ok())
        .collect();
    Left {
        dropped,
        issues,
        origin,
    }
}

fn remove(tx: &Write<'_>, space: &SpaceId) -> Vec<StoredPooledIssue> {
    let removed = of_space(&tx.state(), space);
    for issue in &removed {
        tx.remove(&PooledIssueWriter::new(), &key(space, &issue.url));
    }
    removed
}

fn of_space(state: &State, space: &SpaceId) -> Vec<StoredPooledIssue> {
    (state.find::<PooledIssueKind>(&BY_SPACE, &Key::new(space.as_str())))
        .cloned()
        .collect()
}

fn of_issue(state: &State, url: &str) -> Vec<StoredPooledIssue> {
    (state.find::<PooledIssueKind>(&BY_URL, &Key::new(url)))
        .cloned()
        .collect()
}

pub fn links_issue(state: &State, url: &str) -> bool {
    !of_issue(state, url).is_empty()
}

pub fn stands_for(state: &State, url: &str, login: &str) -> bool {
    (of_issue(state, url).iter()).any(|issue| {
        (issue.assignee.as_deref()).is_some_and(|assignee| assignee.eq_ignore_ascii_case(login))
    })
}

fn record_assignee(
    tx: &Write<'_>,
    space: &SpaceId,
    url: &str,
    (login, added): (&str, bool),
) -> Option<Dropped> {
    let Some(issue) = tx.state().get::<PooledIssueKind>(&key(space, url)).cloned() else {
        return added.then(|| unowned(tx, url, login));
    };
    if added {
        record_assignment(tx, url, login);
    }
    let issue = StoredPooledIssue {
        assignee: Some(login.to_owned()),
        ..issue
    };
    tx.put(&PooledIssueWriter::new(), issue);
    None
}

fn unowned(tx: &Write<'_>, url: &str, login: &str) -> Dropped {
    record_assignment(tx, url, login);
    Dropped {
        url: url.to_owned(),
        login: login.to_owned(),
    }
}

fn ungranted(state: &State, space: &SpaceId, url: &str) -> bool {
    (state.get::<PooledIssueKind>(&key(space, url))).is_some_and(|issue| !issue.granted)
}

#[cfg(test)]
mod tests;
