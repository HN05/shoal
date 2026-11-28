//! Holds: named claims that keep a space from cleanup. See
//! `docs/design/cleanup.md`.
use crate::Spaces;
use crate::approvals::ApprovalRequestExt;
use crate::daemon::Daemon;
use anyhow::{Result, anyhow, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use shoal_daemon_base::permitted_actions::Action;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::config::repo::Lifetime;

use super::gates::{GuardMode, ResourceGuard};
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
        store,
    },
};
use shoal_protocol::space_names::SpaceSelector;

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
                removing.require_taking_work(tx, &id)?;
                place(tx, &id, &name, reason.as_deref(), placed_by, authority)
            })
            .await?;
        self.touch(&space.id).await;
        Ok(hold)
    }

    /// No resource hook runs in a workspace's worktree while the guard is
    /// held, and the worktree must still be the workspace's own.
    async fn hold_guard(&self, daemon: &dyn Daemon, space: &Space) -> Result<ResourceGuard> {
        let guard = (self.gates).resource_guard(&space.id, GuardMode::Shared)?;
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
            daemon.coordination().notify_approval(daemon, request).await;
        }
        Ok(outcome)
    }

    /// Approving `request` holds the same as acquiring the hold directly.
    /// `None` for other requests and denials.
    pub async fn hold_decision_guard(
        &self,
        daemon: &dyn Daemon,
        request: &ApprovalRequest,
        approve: bool,
    ) -> Result<Option<ResourceGuard>> {
        if !approve || !matches!(request.target, Target::Hold(_)) {
            return Ok(None);
        }
        let space = self.space_by_id(&request.space_id).await?;
        Ok(Some(self.hold_guard(daemon, &space).await?))
    }

    /// An agent releases only the holds agents placed.
    pub async fn release_hold(
        &self,
        selector: &SpaceSelector,
        name: String,
        released_by: HoldPlacer,
    ) -> Result<()> {
        validate::name("hold", &name)?;
        let space = self.space(selector).await?;
        let id = space.id.clone();
        self.store
            .write(move |tx| release(tx, &id, &name, released_by))
            .await?;
        self.touch(&space.id).await;
        self.signals.wake_cleanup();
        Ok(())
    }

    /// A scoped caller releases a hold the user placed only as its
    /// `user_holds` permission allows.
    pub async fn release_hold_as(
        &self,
        daemon: &dyn Daemon,
        caller: Option<&Caller>,
        selector: &SpaceSelector,
        name: String,
    ) -> Result<()> {
        let Some(caller) = caller else {
            return self.release_hold(selector, name, HoldPlacer::User).await;
        };
        let space = self.space(selector).await?;
        let users = (space.holds.iter())
            .any(|hold| hold.name == name && hold.placed_by == HoldPlacer::User);
        if !users {
            return self.release_hold(selector, name, HoldPlacer::Agent).await;
        }
        // A name may repeat, so the space's ID binds the approval.
        let release = format!(
            "release the user's hold {name} on {} ({})",
            space.name, space.id
        );
        let action = Action {
            repository: space.repository_id.as_ref().cloned(),
            ..Action::new(PermissionKey::UserHolds, release)
        };
        daemon
            .coordination()
            .authorize_action(daemon, Some(caller), action)
            .await?;
        self.release_hold(selector, name, HoldPlacer::User).await
    }

    pub async fn holds(&self, selector: &SpaceSelector) -> Result<Vec<SpaceHold>> {
        Ok(self.space(selector).await?.holds.to_vec())
    }

    pub async fn user_holds(&self, id: &SpaceId) -> Result<bool> {
        let id = id.to_owned();
        (self.store)
            .read(move |db| {
                store::exists(
                    db,
                    "SELECT 1 FROM space_holds WHERE space_id=?1 AND placed_by=?2",
                    params![id, HoldPlacer::User],
                )
            })
            .await
    }

    pub async fn has_holds(&self, id: &SpaceId) -> Result<bool> {
        let id = id.to_owned();
        self.store
            .read(move |db| store::exists(db, "SELECT 1 FROM space_holds WHERE space_id=?1", [id]))
            .await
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
    fn ensure(self, tx: &rusqlite::Transaction<'_>, id: &SpaceId, name: &str) -> Result<()> {
        if let Authority::Caller = self {
            return Ok(());
        }
        let held = store::exists(
            tx,
            "SELECT 1 FROM space_holds WHERE space_id=?1 AND name=?2",
            params![id, name],
        )?;
        let approved = approvals::current(tx, id, &Target::Hold(name.to_owned()), name)?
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
    tx: &rusqlite::Transaction<'_>,
    id: &SpaceId,
    name: &str,
    reason: Option<&str>,
    placed_by: HoldPlacer,
    authority: Authority,
) -> Result<SpaceHold> {
    authority.ensure(tx, id, name)?;
    insert(tx, id, name, reason, placed_by)?;
    let hold = tx.query_row(
        &format!("{COLUMNS} WHERE space_id=?1 AND name=?2"),
        params![id, name],
        row,
    )?;
    Ok(hold)
}

/// An agent releases only the holds agents placed. Releasing ends the
/// hold's approval, so holding it again needs another.
fn release(
    tx: &rusqlite::Transaction<'_>,
    id: &SpaceId,
    name: &str,
    released_by: HoldPlacer,
) -> Result<()> {
    let placed_by: Option<HoldPlacer> = tx
        .query_row(
            "SELECT placed_by FROM space_holds WHERE space_id=?1 AND name=?2",
            params![id, name],
            |row| row.get(0),
        )
        .optional()?;
    ensure!(
        released_by == HoldPlacer::User || placed_by != Some(HoldPlacer::User),
        "hold {name} is the user's; scoped processes release only the holds agents placed"
    );
    tx.execute(
        "DELETE FROM space_holds WHERE space_id=?1 AND name=?2",
        params![id, name],
    )?;
    approvals::release(tx, id, &Target::Hold(name.to_owned()), name)?;
    Ok(())
}

/// Runs in the transaction that approved `request`, and refuses where a new
/// hold is refused: a decision never stands without its hold.
pub fn place_approved(
    tx: &rusqlite::Transaction<'_>,
    request: &ApprovalRequest,
    removing: &crate::spaces::Removing,
) -> Result<()> {
    let Target::Hold(name) = &request.target else {
        return Ok(());
    };
    removing.require_taking_work(tx, &request.space_id)?;
    let reason = Some(request.reason.as_str()).filter(|reason| !reason.is_empty());
    insert(tx, &request.space_id, name, reason, HoldPlacer::Agent)
}

fn insert(
    db: &Connection,
    id: &SpaceId,
    name: &str,
    reason: Option<&str>,
    placed_by: HoldPlacer,
) -> Result<()> {
    db.execute(
        "INSERT INTO space_holds(space_id,name,reason,created_at,placed_by) VALUES (?1,?2,?3,?4,?5)
         ON CONFLICT(space_id,name) DO NOTHING",
        params![id, name, reason, crate::time::UnixTime::now(), placed_by],
    )?;
    Ok(())
}

const COLUMNS: &str = "SELECT space_id,name,reason,created_at,placed_by FROM space_holds";

/// By name.
pub fn list(db: &Connection, id: &SpaceId) -> Result<Vec<SpaceHold>> {
    Ok(db
        .prepare_cached(&format!("{COLUMNS} WHERE space_id=?1 ORDER BY name"))?
        .query_map([id], row)?
        .collect::<rusqlite::Result<_>>()?)
}

fn row(row: &rusqlite::Row<'_>) -> rusqlite::Result<SpaceHold> {
    Ok(SpaceHold {
        space_id: row.get(0)?,
        name: row.get(1)?,
        reason: row.get(2)?,
        created_at: row.get(3)?,
        placed_by: row.get(4)?,
    })
}

#[cfg(test)]
mod tests;
