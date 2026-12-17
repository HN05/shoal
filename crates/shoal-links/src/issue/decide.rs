use std::collections::HashSet;

use shoal_forge_types::items::reference::ItemRef;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::{Actor, IssueAssignee};

use super::agents::Linker;
use super::details::Linked;

pub fn linkers(linked: Vec<Linked<SpaceId>>) -> Vec<Linker> {
    (linked.into_iter())
        .filter_map(|linked| {
            Some(Linker {
                assigner: linked.details.linked_by?,
                id: linked.key,
            })
        })
        .collect()
}

pub fn stands_for(linked: &[Linked<SpaceId>], login: &str) -> bool {
    (linked.iter()).any(|linked| {
        (linked.details.assignee.as_deref())
            .is_some_and(|assignee| assignee.eq_ignore_ascii_case(login))
    })
}

pub fn worked(linked: Vec<Linked<ItemRef>>) -> Vec<ItemRef> {
    (linked.into_iter())
        .filter(|linked| linked.details.linked_by.is_some())
        .map(|linked| linked.key)
        .collect()
}

pub fn agents_assigned(linked: Vec<Linked<ItemRef>>) -> Vec<ItemRef> {
    (linked.into_iter())
        .filter(|linked| linked.details.linked_by == Some(Actor::Agent))
        .map(|linked| linked.key)
        .collect()
}

pub fn assignees(
    linked: Vec<Linked<ItemRef>>,
    added: &HashSet<(String, String)>,
) -> Vec<IssueAssignee> {
    let mut assignees = Vec::new();
    for Linked { key: url, details } in linked {
        if let Some(login) = &details.assignee {
            let key = (url.url().to_owned(), login.to_lowercase());
            assignees.push(IssueAssignee {
                url: url.clone(),
                account: Actor::User,
                added: added.contains(&key),
            });
        }
        if details.linked_by == Some(Actor::Agent) {
            assignees.push(IssueAssignee {
                url,
                account: Actor::Agent,
                added: false,
            });
        }
    }
    assignees
}

#[cfg(test)]
mod tests;
