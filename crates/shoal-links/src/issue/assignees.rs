//! The user's own login among the assignees of the issues spaces link as
//! assigned, under `[issue] assign`.
use std::collections::HashSet;

use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_daemon_base::{
    alerts::{About, NewAlert},
    claims::{Claim, ClaimKind, Wanted},
};
use shoal_forge::items::assignment::{Assignment, AssignmentRequests};
use shoal_forge_types::{ForgeRepo, items::reference::ItemRef};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::alerts::AlertKind;
use shoal_protocol::model::{Actor, IssueAssignee};
use shoal_store::kinds::Index;
use shoal_store::{Key, State, Write};

use super::{decide, details};
use crate::Links;
use shoal_protocol::subscriptions::changes::Affected;

shoal_store::stored_record! {
    /// One of the user's logins that Shoal added to an issue's assignees.
    pub(crate) AssignmentKind(StoredAssignment) kind issue_assignments {
        const INDEXES: &'static [Index<StoredAssignment>] = &[BY_ISSUE];

        fn key(assignment: &StoredAssignment) -> Key {
            assignment_key(&assignment.url, &assignment.login)
        }

        fn affects(state: &State, assignment: &StoredAssignment) -> Vec<Affected> {
            let linking = super::details::of_issue(state, &assignment.url).into_iter();
            linking.map(|linked| Affected::Space(linked.key)).collect()
        }
    }
    schema = crate::SCHEMA;
    writer = AssignmentWriter;
    samples = tests::assignments();
}

/// The logins Shoal added to each issue.
const BY_ISSUE: Index<StoredAssignment> = Index {
    name: "by_issue",
    key: |assignment| Some(Key::new(assignment.url.as_str())),
};

#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredAssignment {
    url: String,
    login: String,
}

/// The key of Shoal's assignment of `login` to the issue `url`: a forge
/// matches logins in any ASCII case, so one assignment holds each.
fn assignment_key(url: &str, login: &str) -> Key {
    Key::of(&[url, &login.to_ascii_lowercase()])
}

/// Record that Shoal added `login` to the issue `url`'s assignees, keeping
/// the spelling it first recorded.
pub(super) fn record_assignment(tx: &Write<'_>, url: &str, login: &str) {
    let state = tx.state();
    if state
        .get::<AssignmentKind>(&assignment_key(url, login))
        .is_none()
    {
        let assignment = StoredAssignment {
            url: url.to_owned(),
            login: login.to_owned(),
        };
        tx.put(&AssignmentWriter::new(), assignment);
    }
}

/// The login a space stood for among an issue's assignees, until it
/// dropped the issue's link.
#[derive(Debug, Clone)]
pub struct Dropped {
    pub url: String,
    pub login: String,
}

impl Links {
    /// Assign the issue `url`, of the repository of `forge`, which the
    /// space `id` just linked as assigned, to the user's own login. Returns
    /// what the caller hears: the issue's other assignees, or why it was
    /// not assigned.
    pub async fn assign_on_forge(
        &self,
        id: &SpaceId,
        forge: &ForgeRepo,
        url: &ItemRef,
    ) -> Vec<String> {
        match (self.assign_recorded(id, forge, url)).await {
            Ok(Some(assignment)) if !assignment.others.is_empty() => {
                vec![also_assigned(url, &assignment.others)]
            }
            Ok(_) => Vec::new(),
            Err(error) => vec![unassigned(url, &error)],
        }
    }

    /// Assign the issue `url` on `forge` to the user's own login, and
    /// record the login for the space `id` and, once Shoal added it, as
    /// Shoal's. A space that dropped the link meanwhile releases the login
    /// again.
    async fn assign_recorded(
        &self,
        id: &SpaceId,
        forge: &ForgeRepo,
        url: &ItemRef,
    ) -> Result<Option<Assignment>> {
        let claim = self.claim_assignee_change(url.url()).await?;
        let assigned = forge.assign_own(&self.forges.user_account(), url).await?;
        let Some(assignment) = assigned else {
            return Ok(None);
        };
        (self.record_shoal_edit(url, assignment.edited.clone())).await;
        let (id, issue, login) = (id.to_owned(), url.clone(), assignment.login.clone());
        let added = assignment.added;
        let dropped = (self.store)
            .write(move |tx| record_assignee(tx, &id, issue.url(), &login, added))
            .await?;
        if let Some(dropped) = dropped {
            claim.release().await?;
            for warning in self.release_assignees(vec![dropped]).await {
                let alert = NewAlert::shoal(AlertKind::UnassignFailed, About::default(), warning);
                self.notifications.notify_user(alert).await;
            }
        }
        Ok(Some(assignment))
    }

    /// Hand the assignees the space `id` stands for to the machine it moved
    /// to: forget them for it, and Shoal's assignments no other space here
    /// links, so ending it here takes none off the forge.
    pub async fn hand_over_assignees(&self, id: &SpaceId) -> Result<()> {
        let id = id.to_owned();
        self.store.write(move |tx| hand_over(tx, &id)).await
    }

    /// Take on the user's assignments `assignees` says Shoal added, which a
    /// restored or moved space `id` carries, so its removal takes them back.
    pub async fn claim_assignees(&self, id: &SpaceId, assignees: Vec<IssueAssignee>) -> Result<()> {
        let id = id.to_owned();
        self.store.write(move |tx| claim(tx, &id, &assignees)).await
    }

    /// Take the user's logins `dropped` names off their issues where Shoal
    /// added them and no space links the issue for the same login any
    /// longer. Returns why each one that stays did.
    pub async fn release_assignees(&self, dropped: Vec<Dropped>) -> Vec<String> {
        let mut warnings = Vec::new();
        for dropped in dropped {
            if let Err(error) = self.release_assignee(&dropped).await {
                let Dropped { url, login } = dropped;
                warnings.push(format!(
                    "{url} keeps its assignee {login}, since unassigning it on the forge failed: {error:#}; \
                     shoal issue edit {url} --remove-assignee {login} takes it off"
                ));
            }
        }
        warnings
    }

    /// [`Self::release_assignees`] for one login. Shoal forgets its
    /// assignment before asking the forge, so a failure leaves the assignee
    /// to the people who see it.
    async fn release_assignee(&self, Dropped { url, login }: &Dropped) -> Result<()> {
        let _claim = self.claim_assignee_change(url).await?;
        let (issue, assignee) = (url.clone(), login.clone());
        let taken = (self.store)
            .write(move |tx| Ok(take_assignment(tx, &issue, &assignee)))
            .await?;
        if !taken {
            return Ok(());
        }
        let url: ItemRef = url.parse()?;
        let forge = self.forges.item_forge(&url).await?;
        let removal = forge
            .unassign(&self.forges.user_account(), &url, login)
            .await?;
        self.record_shoal_edit(&url, removal.edited).await;
        Ok(())
    }

    /// Claim changing the assignees of the issue `url` on its forge, which
    /// a poll that reads the issue meanwhile records as Shoal's own.
    pub async fn claim_assignee_change(&self, url: &str) -> Result<Claim> {
        let wanted = Wanted::exclusive(ClaimKind::IssueAssignees, [url]);
        self.claims.take(wanted).await
    }
}

/// Why the issue `url` was linked but not assigned on the forge.
pub fn unassigned(url: &ItemRef, error: &anyhow::Error) -> String {
    format!("{url} is linked, but assigning it on the forge failed: {error:#}")
}

/// What the caller hears of the issue `url`'s assignees but the accounts
/// Shoal assigns: the `others`.
pub fn also_assigned(url: &ItemRef, others: &[String]) -> String {
    let others = others.join(", ");
    format!("{url} is also assigned to {others}")
}

/// Record that the space `id` stands for the user's `login` among the
/// assignees of the issue `url`, and with `added` that Shoal added it. A
/// space that no longer links the issue gives the login back to release.
pub fn record_assignee(
    db: &Write<'_>,
    id: &SpaceId,
    url: &str,
    login: &str,
    added: bool,
) -> Result<Option<Dropped>> {
    if added {
        record_assignment(db, url, login);
    }
    let linked = details::amend(db, id, url, |details| {
        details.assignee = Some(login.to_owned());
    });
    Ok((!linked).then(|| Dropped {
        url: url.to_owned(),
        login: login.to_owned(),
    }))
}

/// The logins the space `id` stands for among the assignees of the issues
/// `urls` it links as assigned, which it is about to drop.
pub fn dropped(state: &State, id: &SpaceId, urls: &[ItemRef]) -> Vec<Dropped> {
    let mut dropped = Vec::new();
    for url in urls {
        let login = details::get(state, id, url.url()).and_then(|details| details.assignee);
        dropped.extend(login.map(|login| Dropped {
            url: url.url().to_owned(),
            login,
        }));
    }
    dropped
}

/// Record as Shoal's the user's assignees of the space `id` that
/// `assignees` says Shoal added, as a restored or moved space carries them,
/// for the issues the space links with an assignee again.
pub fn claim(tx: &Write<'_>, id: &SpaceId, assignees: &[IssueAssignee]) -> Result<()> {
    let added =
        (assignees.iter()).filter(|assignee| assignee.added && assignee.account == Actor::User);
    for assignee in added {
        let url = assignee.url.url();
        let details = details::get(&tx.state(), id, url);
        if let Some(login) = details.and_then(|details| details.assignee) {
            record_assignment(tx, url, &login);
        }
    }
    Ok(())
}

/// Hand over the user's assignees within the caller's transaction: the
/// space's links no longer say who assigned them, so its agent works none
/// here, and the agent account stays on the issues no other space here
/// links.
pub fn hand_over(db: &Write<'_>, id: &SpaceId) -> Result<()> {
    let issues = crate::linked::assigned_urls(&db.state(), id)?;
    for url in &issues {
        details::amend(db, id, url.url(), |details| details.linked_by = None);
    }
    super::agents::hand_over_agent(db, &issues);
    for Dropped { url, login } in dropped(&db.state(), id, &issues) {
        details::amend(db, id, &url, |details| details.assignee = None);
        take_assignment(db, &url, &login);
    }
    Ok(())
}

/// The user's logins Shoal assigned to the issues `urls`, each with its
/// issue's URL and in lower case.
pub fn shoal_assignments(state: &State, urls: &[&ItemRef]) -> HashSet<(String, String)> {
    let mut added = HashSet::new();
    for url in urls {
        let assignments = state.find::<AssignmentKind>(&BY_ISSUE, &Key::new(url.url()));
        for assignment in assignments {
            added.insert((url.url().to_owned(), assignment.login.to_lowercase()));
        }
    }
    added
}

/// Forget Shoal's assignment of `login` to the issue `url` once no space
/// here, nor a start that waits in this hub's pool, links the issue for
/// that login, returning whether Shoal had made it.
pub fn take_assignment(tx: &Write<'_>, url: &str, login: &str) -> bool {
    let state = tx.state();
    if decide::stands_for(&details::of_issue(&state, url), login)
        || super::pooled::stands_for(&state, url, login)
    {
        return false;
    }
    tx.remove(&AssignmentWriter::new(), &assignment_key(url, login))
}

#[cfg(test)]
pub(in crate::issue) mod tests;
