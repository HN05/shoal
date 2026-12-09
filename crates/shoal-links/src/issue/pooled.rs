//! A pooled start's issues refer to no space, since the pool's record is
//! the start's only record. The pool's transactions keep them in step with
//! it.
mod settling;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_forge_types::items::reference::ItemRef;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::hub::pool::CarriedLogin;
use shoal_store::kinds::Index;
use shoal_store::{Key, State, Write};

use super::{
    assignees::{Dropped, record_assignment, shoal_assignments, take_assignment},
    details,
};

shoal_store::stored_record! {
    /// An issue a start that waits in this hub's pool links as assigned.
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

/// The issues each pooled start links.
const BY_SPACE: Index<StoredPooledIssue> = Index {
    name: "by_space",
    key: |issue| Some(Key::new(issue.space_id.as_str())),
};

/// The pooled starts that link each issue.
const BY_URL: Index<StoredPooledIssue> = Index {
    name: "by_url",
    key: |issue| Some(Key::new(issue.url.as_str())),
};

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredPooledIssue {
    space_id: SpaceId,
    url: String,
    /// The origin of the start's repository, by the key machines match
    /// repositories by, whose config here settles its assignees; none
    /// outside one.
    origin: Option<String>,
    /// The user's login the start stands for among the issue's assignees.
    assignee: Option<String>,
    /// Whether the hub granted the start to a machine, whose grant carries
    /// the user's logins Shoal added: Shoal adds none from then on.
    granted: bool,
}

fn key(id: &SpaceId, url: &str) -> Key {
    Key::of(&[id.as_str(), url])
}

/// What a pooled start that left the pool without a claim leaves this
/// machine to take back off the forge.
#[derive(Debug, Clone)]
pub struct Left {
    /// The user's logins it stood for.
    pub dropped: Vec<Dropped>,
    /// The issues it linked, whose agent account its leaving settles.
    pub issues: Vec<ItemRef>,
    /// The origin of its repository.
    pub origin: Option<String>,
}

/// Record that the pooled start of `space`, in the repository of
/// `origin`, links `issues` as assigned, keeping what an earlier send
/// recorded of each.
pub fn pool(tx: &Write<'_>, space: &SpaceId, issues: &[ItemRef], origin: Option<&str>) {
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
            origin: origin.map(str::to_owned),
            assignee: None,
            granted: false,
        };
        tx.put(&PooledIssueWriter::new(), issue);
    }
}

/// Record that the hub granted the pooled start of `space`, and return the
/// user's logins Shoal added to its issues, which the grant carries to the
/// claimer, as a moved space's package carries them.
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

/// Hand the assignees of the pooled start of `space` to the machine that
/// recorded it: forget its issues, the agent account on those no space
/// here works, and Shoal's assignments of the user's logins no space here
/// stands for, so ending it here takes none off the forge.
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

/// Take on, for the space `id` that this machine recorded from a grant,
/// the user's logins `carried` that the hub added: the space stands for
/// each among its issue's assignees, as Shoal's, whatever this machine's
/// own config assigns, so its removal takes them back. Returns the logins
/// the space does not stand for, as when the user unlinked the issue
/// meanwhile, to release.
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

/// Forget the issues of the pooled start of `space`, which left the pool
/// without a claim, and return what this machine takes back of them.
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

/// Remove the records of the pooled start of `space`, returning them.
fn remove(tx: &Write<'_>, space: &SpaceId) -> Vec<StoredPooledIssue> {
    let removed = of_space(&tx.state(), space);
    for issue in &removed {
        tx.remove(&PooledIssueWriter::new(), &key(space, &issue.url));
    }
    removed
}

/// The issues the pooled start of `space` links.
fn of_space(state: &State, space: &SpaceId) -> Vec<StoredPooledIssue> {
    (state.find::<PooledIssueKind>(&BY_SPACE, &Key::new(space.as_str())))
        .cloned()
        .collect()
}

/// The pooled starts that link the issue `url`.
fn of_issue(state: &State, url: &str) -> Vec<StoredPooledIssue> {
    (state.find::<PooledIssueKind>(&BY_URL, &Key::new(url)))
        .cloned()
        .collect()
}

/// Whether a pooled start links the issue `url`.
pub fn links_issue(state: &State, url: &str) -> bool {
    !of_issue(state, url).is_empty()
}

/// Whether a pooled start stands for the user's `login` among the issue
/// `url`'s assignees, in any letter case.
pub fn stands_for(state: &State, url: &str, login: &str) -> bool {
    (of_issue(state, url).iter()).any(|issue| {
        (issue.assignee.as_deref()).is_some_and(|assignee| assignee.eq_ignore_ascii_case(login))
    })
}

/// Record that the pooled start of `space` stands for the user's `login`
/// among the issue `url`'s assignees, and with `added` that Shoal added it,
/// unless the hub granted the start meanwhile. A start that left the pool
/// gives a login Shoal added back to release.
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

/// Record that Shoal added the user's `login` to the issue `url`, which no
/// space here stands for, and give it back to release, so the release
/// finds Shoal's assignment to take off.
fn unowned(tx: &Write<'_>, url: &str, login: &str) -> Dropped {
    record_assignment(tx, url, login);
    Dropped {
        url: url.to_owned(),
        login: login.to_owned(),
    }
}

/// Whether the hub has yet to grant the pooled start of `space` that links
/// the issue `url`: Shoal adds the user's login while it has.
fn ungranted(state: &State, space: &SpaceId, url: &str) -> bool {
    (state.get::<PooledIssueKind>(&key(space, url))).is_some_and(|issue| !issue.granted)
}

#[cfg(test)]
mod tests;
