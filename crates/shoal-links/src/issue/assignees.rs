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

const BY_ISSUE: Index<StoredAssignment> = Index {
    name: "by_issue",
    key: |assignment| Some(Key::new(assignment.url.as_str())),
};

#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredAssignment {
    url: String,
    login: String,
}

/// A forge matches logins in any ASCII case, so one assignment holds each.
fn assignment_key(url: &str, login: &str) -> Key {
    Key::of(&[url, &login.to_ascii_lowercase()])
}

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

#[derive(Debug, Clone)]
pub struct Dropped {
    pub url: String,
    pub login: String,
}

impl Links {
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

    /// A space that dropped the link meanwhile releases the login again.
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

    pub async fn hand_over_assignees(&self, id: &SpaceId) -> Result<()> {
        let id = id.to_owned();
        self.store.write(move |tx| hand_over(tx, &id)).await
    }

    pub async fn claim_assignees(&self, id: &SpaceId, assignees: Vec<IssueAssignee>) -> Result<()> {
        let id = id.to_owned();
        self.store.write(move |tx| claim(tx, &id, &assignees)).await
    }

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

    /// Shoal forgets its assignment before asking the forge, so a failure
    /// leaves the assignee to the people who see it.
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

    /// A poll that reads the issue meanwhile records the change as Shoal's
    /// own.
    pub async fn claim_assignee_change(&self, url: &str) -> Result<Claim> {
        let wanted = Wanted::exclusive(ClaimKind::IssueAssignees, [url]);
        self.claims.take(wanted).await
    }
}

pub fn unassigned(url: &ItemRef, error: &anyhow::Error) -> String {
    format!("{url} is linked, but assigning it on the forge failed: {error:#}")
}

pub fn also_assigned(url: &ItemRef, others: &[String]) -> String {
    let others = others.join(", ");
    format!("{url} is also assigned to {others}")
}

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
