//! Holds: named claims that keep a space from cleanup. See
//! `docs/design/cleanup.md`.
use crate::Spaces;
use crate::approvals::ApprovalRequestExt;
use crate::daemon::Daemon;
use crate::follow_ups::FollowUps;
use crate::scope::Requester;
use anyhow::{Result, anyhow, ensure};
use shoal_daemon_base::permitted_actions::Action;
use shoal_daemon_base::signals::Wake;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::config::repo::Lifetime;
use shoal_store::among::Among;
use shoal_store::{Read, State, Write};
use std::collections::HashSet;

use crate::{
    config::permissions::PermissionKey,
    model::{HoldPlacer, Space, SpaceHold},
    validate,
    {
        allocation::Allocation,
        approvals::{
            self, ApprovalRequest, HoldSpecification, ReasonRequired, Specification, Target,
        },
        scope::Caller,
    },
};
use shoal_daemon_base::claims::{Claim, ClaimMode};
use shoal_protocol::space_names::SpaceSelector;

pub(crate) mod records;

impl Spaces {
    /// Repeating a held name keeps the hold as it was placed.
    pub async fn acquire_hold(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        name: String,
        reason: Option<String>,
        placed_by: HoldPlacer,
    ) -> Result<SpaceHold> {
        self.place_hold(daemon, selector, name, reason, placed_by, Authority::Caller)
            .await
    }

    /// Checks `authority` in the transaction that places the hold.
    pub async fn place_hold(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        name: String,
        reason: Option<String>,
        placed_by: HoldPlacer,
        authority: Authority,
    ) -> Result<SpaceHold> {
        validate::name("hold", &name)?;
        validate::reason("hold", reason.as_deref())?;
        let space = self.space(selector).await?;
        let _guard = self.hold_guard(daemon, &space).await?;
        let id = space.id.clone();
        let removing = self.space_removals.clone();
        let hold = (self.store)
            .write(move |tx| {
                removing.require_taking_work(&tx.read(), &id)?;
                place(tx, &id, &name, reason.as_deref(), placed_by, authority)
            })
            .await?;
        self.touch(&space.id).await;
        Ok(hold)
    }

    /// No resource hook runs in a workspace's worktree while the guard is
    /// held, and the worktree must still be the workspace's own.
    async fn hold_guard(&self, daemon: &dyn Daemon, space: &Space) -> Result<Claim> {
        let guard = (self.claims).space_resources([&space.id], ClaimMode::Shared);
        let guard = guard.await?;
        if let Some(workspace) = space.to_workspace() {
            self.verify_worktree(daemon, &workspace).await?;
        }
        Ok(guard)
    }

    /// The space's coordinator, or the user without one, approves the
    /// request, and approval places the hold. Asking again returns the hold.
    pub async fn request_hold(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        name: String,
        reason: Option<String>,
    ) -> Result<Allocation<SpaceHold>> {
        validate::name("hold", &name)?;
        let space = self.space(selector).await?;
        let id = &space.id;
        // Acquiring returns the held one, with every check acquisition makes.
        if space.holds.iter().any(|hold| hold.name == name) {
            return Ok(Allocation::Granted(
                self.place_hold(
                    daemon,
                    &SpaceSelector::id(id),
                    name,
                    reason,
                    HoldPlacer::Agent,
                    Authority::Approval,
                )
                .await?,
            ));
        }
        let request = ApprovalRequest::new(
            id,
            Target::Hold(name.clone()),
            &name,
            Specification::Hold(HoldSpecification { hold: name.clone() }),
            Lifetime::Lease,
            reason.as_deref(),
        );
        let pending = daemon.coordination().request_approval(request).await.map_err(|error| {
            if error.is::<ReasonRequired>() {
                anyhow!(
                    "holding your own space needs approval; request it with shoal acquire hold --name {name} --reason <why>"
                )
            } else {
                error
            }
        })?;
        let outcome = match pending {
            Some(pending) => Allocation::Approval(Box::new(pending)),
            None => Allocation::Granted(
                self.place_hold(
                    daemon,
                    &SpaceSelector::id(id),
                    name,
                    reason,
                    HoldPlacer::Agent,
                    Authority::Approval,
                )
                .await?,
            ),
        };
        if let Allocation::Approval(request) = &outcome {
            daemon
                .coordination()
                .notify_approval(daemon.coordination_daemon(), request)
                .await;
        }
        Ok(outcome)
    }

    /// Approving the hold `request` holds the same as acquiring the hold
    /// directly.
    pub async fn hold_decision_guard(
        &self,
        daemon: &dyn Daemon,
        request: &ApprovalRequest,
    ) -> Result<Claim> {
        let space = self.space_by_id(&request.space_id).await?;
        self.hold_guard(daemon, &space).await
    }

    /// An agent releases only the holds agents placed.
    pub async fn release_hold(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        name: String,
        released_by: HoldPlacer,
    ) -> Result<()> {
        validate::name("hold", &name)?;
        let space = self.space(selector).await?;
        let id = space.id.clone();
        let follow_ups = (self.store)
            .write(move |tx| release(tx, &id, &name, released_by))
            .await?;
        self.touch(&space.id).await;
        self.follow_up(daemon, follow_ups).await
    }

    /// The user releases their own holds; an agent releases a hold the user
    /// placed only as its `user_holds` permission allows.
    pub async fn release_hold_as(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        selector: &SpaceSelector,
        name: String,
    ) -> Result<()> {
        if caller.actor() == shoal_protocol::model::Actor::User {
            return self
                .release_hold(daemon, selector, name, HoldPlacer::User)
                .await;
        }
        let space = self.space(selector).await?;
        let users = (space.holds.iter())
            .any(|hold| hold.name == name && hold.placed_by == HoldPlacer::User);
        if !users {
            return self
                .release_hold(daemon, selector, name, HoldPlacer::Agent)
                .await;
        }
        // A name may repeat, so the space's ID binds the approval.
        let release = format!(
            "release the user's hold {name} on {} ({})",
            space.name, space.id
        );
        let action = Action {
            repository: space.repository_id().cloned(),
            ..Action::new(PermissionKey::UserHolds, release)
        };
        daemon
            .coordination()
            .authorize_action(daemon.coordination_daemon(), caller, action)
            .await?;
        self.release_hold(daemon, selector, name, HoldPlacer::User)
            .await
    }

    pub async fn holds(&self, selector: &SpaceSelector) -> Result<Vec<SpaceHold>> {
        Ok(self.space(selector).await?.holds.to_vec())
    }

    pub fn user_holds(&self, id: &SpaceId) -> bool {
        let holds = records::list(&self.store.state(), id);
        holds.iter().any(|hold| hold.placed_by == HoldPlacer::User)
    }

    pub fn has_holds(&self, id: &SpaceId) -> bool {
        !records::list(&self.store.state(), id).is_empty()
    }
}

#[derive(Clone, Copy)]
pub enum Authority {
    /// The caller may hold the space: the user, or an agent above it.
    Caller,
    /// The space's own agent holds it only with approval: the hold already
    /// placed, or an approved request. A release in between ends either.
    Approval,
}

impl Authority {
    fn ensure(self, db: &Read<'_>, id: &SpaceId, name: &str) -> Result<()> {
        if let Authority::Caller = self {
            return Ok(());
        }
        let held = records::hold(db.state(), id, name).is_some();
        let approved = approvals::current(db, id, &Target::Hold(name.to_owned()), name)?
            .is_some_and(|request| request.status == approvals::DecisionStatus::Approved);
        ensure!(
            held || approved,
            "the approval for hold {name} ended; request it again with shoal acquire hold --name {name} --reason <why>"
        );
        Ok(())
    }
}

/// Returns the hold as it stands: a held name keeps the hold as it was
/// placed.
fn place(
    tx: &Write<'_>,
    id: &SpaceId,
    name: &str,
    reason: Option<&str>,
    placed_by: HoldPlacer,
    authority: Authority,
) -> Result<SpaceHold> {
    authority.ensure(&tx.read(), id, name)?;
    records::insert(tx, id, name, reason, placed_by);
    records::hold(&tx.state(), id, name).ok_or_else(|| anyhow!("hold {name} was not placed"))
}

/// An agent releases only the holds agents placed. Releasing ends the
/// hold's approval, so holding it again needs another.
/// Cleanup reads the space's holds.
fn release(tx: &Write<'_>, id: &SpaceId, name: &str, released_by: HoldPlacer) -> Result<FollowUps> {
    let placed_by = records::hold(&tx.state(), id, name).map(|hold| hold.placed_by);
    ensure!(
        released_by == HoldPlacer::User || placed_by != Some(HoldPlacer::User),
        "hold {name} is the user's; scoped processes release only the holds agents placed"
    );
    records::delete(tx, id, name);
    approvals::release(tx, id, &Target::Hold(name.to_owned()), name)?;
    Ok(FollowUps::wake(Wake::Cleanup))
}

/// Runs in the transaction that approved `request`, and refuses where a new
/// hold is refused: a decision never stands without its hold.
pub fn place_approved(
    tx: &Write<'_>,
    request: &ApprovalRequest,
    removing: &crate::removing::Removing,
) -> Result<()> {
    let Target::Hold(name) = &request.target else {
        return Ok(());
    };
    removing.require_taking_work(&tx.read(), &request.space_id)?;
    let reason = Some(request.reason.as_str()).filter(|reason| !reason.is_empty());
    records::insert(tx, &request.space_id, name, reason, HoldPlacer::Agent);
    Ok(())
}

/// The spaces `among` covers that anything holds.
pub fn held_among(state: &State, among: &Among) -> HashSet<SpaceId> {
    let ids = among.ids().iter();
    ids.filter(|id| !records::list(state, id).is_empty())
        .cloned()
        .collect()
}

/// Refuses the removal of `worktree` for every space while a space that
/// holds it has a hold the user placed, as such a hold refuses the removal
/// of the space.
pub(crate) fn ensure_no_user_held_holder(
    state: &State,
    worktree: &shoal_ids::worktree_ids::WorktreeId,
) -> Result<()> {
    let accessors = crate::accesses::records::accessors(state, worktree);
    let user_held = (accessors.iter())
        .filter(|access| access.hold)
        .find(|access| {
            (records::list(state, &access.space).iter())
                .any(|hold| hold.placed_by == HoldPlacer::User)
        });
    if let Some(access) = user_held {
        anyhow::bail!(
            "{} holds worktree {worktree} and has holds, which are the user's; ask the user to remove it",
            shoal_store::spaces::shown(state, &access.space)
        );
    }
    Ok(())
}

/// By name.
pub fn list(state: &State, id: &SpaceId) -> Vec<SpaceHold> {
    records::list(state, id)
}

#[cfg(test)]
mod tests;
