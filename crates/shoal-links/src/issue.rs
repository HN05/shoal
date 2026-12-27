pub mod agent_settles;
pub mod agents;
pub mod assignees;
pub(crate) mod decide;
pub mod details;
mod elsewhere;
mod overlaps;
pub mod pooled;
pub mod subjects;
pub mod workers;

use shoal_store::{
    Write,
    tree::{OwnAgents, TrackedAgents},
};
use std::collections::HashSet;
use std::sync::Arc;

use anyhow::{Result, ensure};
use shoal_core::refusal::{Reason, Refusal};
use shoal_daemon_base::events::{self, EventKind};
use shoal_daemon_base::signals::Wake;
use shoal_forge_types::{
    ForgeRepo,
    items::{
        link::ItemKind,
        reference::{ItemInput, ItemRef},
    },
};
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    links::issue::{Claim, Registration},
    model::{Actor, Relation},
    space_names::SpaceSelector,
};

use crate::{Links, assignment::Origin, daemon::Daemon, follow_ups::FollowUps, space::LinkSpace};
use assignees::Dropped;
use details::Details;
use elsewhere::Elsewhere;
use workers::Claimant;

pub struct Assignment {
    pub title: Option<String>,
    pub assigner: Actor,
    pub origin: Origin,
    pub sharing: Sharing,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Sharing {
    Asked(Claim),
    Carried { prs: Vec<ItemRef> },
}

impl Assignment {
    pub fn sole(assigner: Actor) -> Self {
        Self {
            title: None,
            origin: Origin::Existing,
            assigner,
            sharing: Sharing::Asked(Claim::Sole),
        }
    }
}

impl Sharing {
    fn claim(&self) -> Claim {
        match self {
            Self::Asked(claim) => *claim,
            Self::Carried { .. } => Claim::Shared,
        }
    }
}

pub struct Unlinked {
    pub removed: Vec<ItemRef>,
    pub dropped: Vec<Dropped>,
}

impl Links {
    pub async fn set_issue(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        input: &ItemInput,
        assignment: Assignment,
    ) -> Result<Vec<String>> {
        let id = self.link_space(daemon, selector).await?.id.to_owned();
        let _claim = self.claims.space_items([&id]).await?;
        self.set_issue_gated(daemon, &SpaceSelector::id(&id), input, assignment)
            .await
    }

    /// As [`Self::set_issue`] does for the space `id`, found by its ID,
    /// acting in `repository` when the space has no repository of its own.
    pub async fn set_issue_in(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        (id, repository): (&SpaceId, &RepositoryId),
        input: &ItemInput,
        assignment: Assignment,
    ) -> Result<Vec<String>> {
        let _claim = self.claims.space_items([id]).await?;
        let space = daemon.spaces().acting_space(id).await?;
        let space = self.space_acting_in(daemon, space, repository).await?;
        self.assign_issue(daemon, space, input, assignment).await
    }

    pub async fn set_issue_gated(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        input: &ItemInput,
        assignment: Assignment,
    ) -> Result<Vec<String>> {
        let space = self.link_space(daemon, selector).await?;
        self.assign_issue(daemon, space, input, assignment).await
    }

    /// Links and assigns the issue `input` names to `space`, under the
    /// claim on its items the caller holds.
    async fn assign_issue(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        space: crate::space::LinkSpace,
        input: &ItemInput,
        assignment: Assignment,
    ) -> Result<Vec<String>> {
        daemon.spaces().verify_space(&space).await?;
        let (forge, url) = self.issue_forge(space.origin_path(), input).await?;
        let elsewhere = (self.claim_elsewhere(daemon, &space.id, &url, &assignment)).await?;
        let mut warnings = elsewhere.warnings;
        let (fresh, follow_ups) = self
            .persist_issue_assignment(daemon, &space.id, &url, assignment, elsewhere.line)
            .await?;
        self.follow_up(daemon, follow_ups).await;
        warnings.extend(
            self.assign_linked(daemon, &space, &forge, &url, fresh)
                .await,
        );
        Ok(warnings)
    }

    pub async fn check_new_claim(
        &self,
        daemon: &dyn Daemon,
        url: &ItemRef,
        parent: &SpaceId,
        claim: Claim,
    ) -> Result<()> {
        let claimant = Claimant::Below(parent);
        let line = (self
            .check_claim_elsewhere(daemon, url, claimant, claim)
            .await?)
            .line;
        let (owned_url, owned_parent) = (url.clone(), parent.clone());
        let records = self.records.clone();
        self.store
            .read(move |read| {
                let claimant = Claimant::Below(&owned_parent);
                let checked = (claimant, &line);
                workers::check_claim(read, &*records, &owned_url, checked, claim).map(drop)
            })
            .await
    }

    async fn claim_elsewhere(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        url: &ItemRef,
        assignment: &Assignment,
    ) -> Result<Elsewhere> {
        let claim = match assignment.sharing {
            Sharing::Asked(claim) => claim,
            Sharing::Carried { .. } => {
                let line = (self.line_elsewhere(daemon, url, Claimant::Space(id))).await?;
                return Ok(Elsewhere {
                    warnings: Vec::new(),
                    line,
                });
            }
        };
        let assigned = crate::linked::assigned_urls(&self.store.state(), id)?;
        if assigned.contains(url) {
            return Ok(Elsewhere::default());
        }
        (self.check_claim_elsewhere(daemon, url, Claimant::Space(id), claim)).await
    }

    async fn assign_linked(
        &self,
        daemon: &dyn Daemon,
        space: &LinkSpace,
        forge: &ForgeRepo,
        url: &ItemRef,
        fresh: bool,
    ) -> Vec<String> {
        let assign = match daemon.settings().acting_settings(space).await {
            Ok(settings) => settings.issue.assign,
            Err(error) => return vec![assignees::unassigned(url, &error)],
        };
        let mut warnings = Vec::new();
        if fresh && assign.user() {
            warnings.extend(self.assign_on_forge(&space.id, forge, url).await);
        }
        if assign.agent() {
            // The user's assignment names the others already.
            let others = !assign.user();
            warnings.extend(self.assign_linked_agent(daemon, url, others).await);
        }
        warnings
    }

    async fn persist_issue_assignment(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        id: &SpaceId,
        url: &ItemRef,
        assignment: Assignment,
        line: HashSet<SpaceId>,
    ) -> Result<(bool, FollowUps)> {
        let agents = daemon.agents().own_agents().await?;
        let tracked = daemon.agents().tracked_agents().await;
        let (id, url, links) = (id.to_owned(), url.clone(), self.clone());
        self.store
            .write(move |tx| {
                let agents = (&agents, &tracked);
                links.assign(tx, &id, &url, (&assignment, &line), agents)
            })
            .await
    }

    pub async fn clear_issue(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        input: Option<&ItemInput>,
    ) -> Result<Vec<String>> {
        let id = self.link_space(daemon, selector).await?.id.to_owned();
        let _claim = self.claims.space_items([&id]).await?;
        let space = self.link_space(daemon, &SpaceSelector::id(&id)).await?;
        let selected = match input {
            Some(input) => Some(self.issue_forge(space.origin_path(), input).await?.1),
            None => None,
        };
        let links = self.clone();
        let (unlinked, follow_ups) = self
            .store
            .write(move |tx| links.unlink(tx, &id, selected.as_ref().map(ItemRef::url)))
            .await?;
        self.follow_up(daemon, follow_ups).await;
        let Unlinked { removed, dropped } = unlinked;
        let mut warnings = self.release_assignees(dropped).await;
        warnings.extend(self.settle_issue_agents(daemon, &space, &removed).await);
        Ok(warnings)
    }

    pub async fn issue_registrations(&self, id: &SpaceId) -> Result<Vec<Registration>> {
        let (id, records) = (id.to_owned(), self.records.clone());
        self.store
            .read(move |read| {
                let issues = crate::linked::assigned_issues(read.state(), &id)?.into_iter();
                let beyond = HashSet::new();
                (issues.map(|issue| {
                    let claimant = Claimant::Space(&id);
                    let url = issue.url.url();
                    let workers = workers::workers(read, &*records, url, claimant, &beyond)?;
                    Ok(Registration {
                        url: issue.url,
                        error: issue.error,
                        workers,
                    })
                }))
                .collect()
            })
            .await
    }

    /// `line` holds the ancestor line's spaces that only the hub's directory
    /// shows. Returns whether the forge has yet to show the link: no assignee
    /// is recorded for it, as for a new one or one whose assignment failed.
    /// A new link that others work too records their alerts with it.
    pub fn assign(
        &self,
        db: &Write<'_>,
        id: &SpaceId,
        issue: &ItemRef,
        (assignment, line): (&Assignment, &HashSet<SpaceId>),
        (agents, tracked): (&OwnAgents, &TrackedAgents),
    ) -> Result<(bool, FollowUps)> {
        self.records.spaces().ensure_accepts_links(&db.read(), id)?;
        // Sharing the issue tells its other workers and their coordinators.
        shoal_daemon_base::alerts::ensure_tells(&db.state(), id)?;
        let new = !crate::linked::assigned_urls(&db.state(), id)?.contains(issue);
        let shared = match new {
            true => {
                let claim = assignment.sharing.claim();
                let checked = (Claimant::Space(id), line);
                workers::check_claim(&db.read(), &*self.records, issue, checked, claim)?
            }
            false => Vec::new(),
        };
        let fresh = self.record_assignment(db, id, issue.url(), assignment, new)?;
        let follow_ups = assignment
            .origin
            .record(db, id, vec![issue.clone()], new, agents);
        if shared.is_empty() {
            return Ok((fresh, follow_ups));
        }
        let overlap = overlaps::Overlap {
            id,
            url: issue,
            others: shared,
            sharing: &assignment.sharing,
        };
        let told = overlaps::tell(db, &*self.records, tracked, overlap)?;
        Ok((fresh, follow_ups.and(told)))
    }

    fn record_assignment(
        &self,
        db: &Write<'_>,
        id: &SpaceId,
        url: &str,
        assignment: &Assignment,
        new: bool,
    ) -> Result<bool> {
        let (title, assigner) = (assignment.title.clone(), assignment.assigner);
        let recorded = match details::link(db, id, url) {
            true => Details::assigned(title, assigner),
            false => {
                (details::get(&db.state(), id, url).unwrap_or_default()).reassigned(title, assigner)
            }
        };
        let assignee = recorded.assignee.clone();
        details::keep(db, id, url, recorded)?;
        if new {
            self.drop_recorded_for_assignment(db, id, url)?;
            events::record_link(
                db,
                id,
                EventKind::Linked,
                Relation::Assigned,
                ItemKind::Issue,
                url,
            )?;
        }
        Ok(assignee.is_none())
    }

    pub fn unlink(
        &self,
        db: &Write<'_>,
        id: &SpaceId,
        selected: Option<&str>,
    ) -> Result<(Unlinked, FollowUps)> {
        self.records.spaces().ensure_accepts_links(&db.read(), id)?;
        let mut removed = crate::linked::assigned_urls(&db.state(), id)?;
        if let Some(url) = selected {
            removed.retain(|issue| issue.url() == url);
            ensure!(
                !removed.is_empty(),
                Refusal::new(Reason::NotFound, format!("issue is not linked: {url}"))
            );
        }
        self.forget_assigned(db, id, ItemKind::Issue, &removed)?;
        let dropped = assignees::dropped(&db.state(), id, &removed);
        for url in &removed {
            details::unlink(db, id, url.url());
        }
        let unlinked = Unlinked { removed, dropped };
        Ok((unlinked, FollowUps::wake(Wake::Cleanup)))
    }
}

#[cfg(test)]
mod tests;
