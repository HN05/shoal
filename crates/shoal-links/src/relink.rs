use std::sync::Arc;

use shoal_daemon_base::callers::{Caller, Requester};
use shoal_forge_types::items::reference::ItemRef;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    links::issue::Claim,
    model::{Actor, IssueAssignee, LinkedItem, Relation, SpaceLinks},
    space_names::SpaceSelector,
};

use crate::{
    Links,
    daemon::Daemon,
    issue::{Assignment, Sharing},
};

impl Links {
    pub async fn relink_space(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        id: &SpaceId,
        links: &SpaceLinks,
        caller: &Caller,
    ) -> Vec<String> {
        let mut warnings = Vec::new();
        let actor = caller.actor();
        let carried = match actor {
            Actor::Agent => &[][..],
            Actor::User => &links.assignees[..],
        };
        for issue in &links.issues {
            let (selector, input) = (SpaceSelector::id(id), issue.url.clone().into());
            let assignment = Assignment {
                title: issue.title.clone(),
                origin: crate::assignment::Origin::Existing,
                assigner: assigned_as(carried, &issue.url, actor),
                sharing: Sharing::Carried {
                    prs: (links.prs.iter()).map(|pr| pr.url.clone()).collect(),
                },
            };
            match (self.set_issue(daemon, &selector, &input, assignment)).await {
                Ok(assigned) => warnings.extend(assigned),
                Err(error) => warnings.push(format!("cannot link issue {}: {error:#}", issue.url)),
            }
        }
        if let Err(error) = self.claim_assignees(id, carried.to_vec()).await {
            warnings.push(format!("cannot record the issues' assignees: {error:#}"));
        }
        warnings.extend(self.relink_recorded(daemon, id, links, caller).await);
        if let Some(issue) = &links.subject
            && let Err(error) = self.restore_subject(daemon, id, issue).await
        {
            warnings.push(format!("cannot restore the watch on {issue}: {error:#}"));
        }
        warnings
    }

    async fn relink_recorded(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        id: &SpaceId,
        links: &SpaceLinks,
        caller: &Caller,
    ) -> Vec<String> {
        if caller.controls_every_space() {
            return match self.link_recorded(daemon, id, recorded(links)).await {
                Ok(()) => Vec::new(),
                Err(error) => vec![format!("cannot link opened and related items: {error:#}")],
            };
        };
        let mut warnings = Vec::new();
        for (relation, item) in recorded(links) {
            let (selector, input) = (SpaceSelector::id(id), item.url.clone().into());
            let linked = self.link_item(
                daemon,
                &selector,
                item.kind(),
                &input,
                relation,
                item.title,
                Claim::Shared,
                caller,
            );
            if let Err(error) = linked.await {
                warnings.push(format!("cannot link {}: {error:#}", item.url));
            }
        }
        warnings
    }
}

fn assigned_as(carried: &[IssueAssignee], url: &ItemRef, actor: Actor) -> Actor {
    let agents =
        (carried.iter()).any(|assignee| assignee.url == *url && assignee.account == Actor::Agent);
    match agents {
        true => Actor::Agent,
        false => actor,
    }
}

/// A record taken before an item had one relation can list it under several:
/// the assignment wins, else opened.
fn recorded(links: &SpaceLinks) -> Vec<(Relation, LinkedItem)> {
    (links.relations().into_iter())
        .filter(|(relation, item)| {
            *relation != Relation::Assigned
                && links.relations_of(&item.url).first() == Some(relation)
        })
        .collect()
}

#[cfg(test)]
mod tests;
