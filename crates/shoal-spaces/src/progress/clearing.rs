//! Clearing the blockers of each space's progress: those the forge says
//! cleared, spaces done at their current HEAD or removed, and issues done in
//! a workspace of the space's repository that links them, as admission
//! decides for a launch, and blockers whose dependency was removed, or
//! whose line of a "Blocked by" section was deleted, on the forge. A failed
//! lookup keeps its blocker and records why.
use crate::Spaces;
use crate::daemon::Daemon;
use rusqlite::Connection;
use shoal_store::among::Among;
use shoal_store::{Read, Write};
use std::collections::{BTreeSet, HashMap, HashSet};

use anyhow::Result;

use super::blocker_sections::{DeletedLines, Listed};
use super::issue_blockers::lines;
use super::{Plan, dependencies::Pair, rows, settle, stored, write};
use crate::follow_ups::FollowUps;
use crate::{
    blockers::{Lookup, Lookups, Target},
    state::BlockerKind,
    time::UnixTime,
};
use shoal_forge_types::items::reference::ItemRef;
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::events::BlockerEvent;

pub struct Cleared {
    pub space: SpaceId,
    pub cleared: Vec<BlockerEvent>,
}

pub(super) struct Blocked {
    pub space: SpaceId,
    repository: Option<RepositoryId>,
    pub plan: Plan,
}

impl Spaces {
    pub async fn progress_forge_blockers(&self) -> Result<HashSet<Target>> {
        let blocked = self.store.read(blocked_plans).await?;
        Ok((blocked.iter())
            .flat_map(|blocked| blocked.plan.targets())
            .filter(|(kind, _)| {
                matches!(
                    kind,
                    BlockerKind::Issue | BlockerKind::Pr | BlockerKind::CiRun
                )
            })
            .collect())
    }

    /// The issues spaces' blockers name, each with those spaces. A blocker
    /// goes once its issue closes, so each was open at the last lookup.
    pub async fn blocking_issues(&self) -> Result<HashMap<ItemRef, Vec<SpaceId>>> {
        self.blocking(&[BlockerKind::Issue]).await
    }

    /// The issues and PRs spaces' blockers name, each with those spaces.
    pub async fn blocking_items(&self) -> Result<HashMap<ItemRef, Vec<SpaceId>>> {
        self.blocking(&[BlockerKind::Issue, BlockerKind::Pr]).await
    }

    /// The items of `kinds` that spaces' blockers name, each with those
    /// spaces.
    async fn blocking(&self, kinds: &[BlockerKind]) -> Result<HashMap<ItemRef, Vec<SpaceId>>> {
        let blocked = self.store.read(blocked_plans).await?;
        let mut items: HashMap<ItemRef, Vec<SpaceId>> = HashMap::new();
        for blocked in blocked {
            let targets = (blocked.plan.targets()).filter(|(kind, _)| kinds.contains(kind));
            for (_, target) in targets {
                let Ok(url) = target.parse::<ItemRef>() else {
                    continue;
                };
                let spaces = items.entry(url).or_default();
                if !spaces.contains(&blocked.space) {
                    spaces.push(blocked.space.clone());
                }
            }
        }
        Ok(items)
    }

    /// Journals each, and returns what changed of the spaces where any
    /// cleared. Also forgets the issues' own lines someone deleted.
    pub async fn clear_progress_blockers(
        &self,
        daemon: &dyn Daemon,
        lookups: &Lookups,
    ) -> Result<Vec<Cleared>> {
        let blocked = self.store.read(blocked_plans).await?;
        let plans = blocked.iter().map(|blocked| &blocked.plan);
        // The claims keep Shoal from changing the dependencies and sections
        // read until their blockers are cleared, so none reads as removed
        // by mistake.
        let (removed, claim) = self.removed_dependencies(plans).await?;
        let listed: Vec<Listed> = (blocked.iter())
            .flat_map(|blocked| {
                (blocked.plan.blockers.iter()).map(|stored| Listed {
                    space: blocked.space.clone(),
                    stored: stored.clone(),
                })
            })
            .collect();
        let lines = lines::all(&self.store.state());
        let (deleted, section_claim) = self.deleted_lines(daemon, &listed, &lines).await?;
        let mut changed = Vec::new();
        let mut follow_ups = FollowUps::default();
        let mut failure = None;
        for space in blocked {
            let gone = (&removed, &deleted);
            match (self.clear_space_blockers(daemon, space, lookups, gone)).await {
                Ok((cleared, more)) => {
                    changed.extend(cleared);
                    follow_ups = follow_ups.and(more);
                }
                Err(error) => {
                    failure.get_or_insert(error);
                }
            }
        }
        match self.forget_deleted_lines(&deleted).await {
            Ok(forgotten) => follow_ups = follow_ups.and(forgotten),
            Err(error) => {
                failure.get_or_insert(error);
            }
        }
        // Removing a dependency or writing a section claims its item too.
        drop((claim, section_claim));
        self.follow_up(daemon, follow_ups).await?;
        failure.map_or(Ok(changed), Err)
    }

    /// Forget the issues' own lines that someone deleted, as `deleted`
    /// names them, with what writes the sections they leave.
    async fn forget_deleted_lines(&self, deleted: &DeletedLines) -> Result<FollowUps> {
        if deleted.is_empty() {
            return Ok(FollowUps::default());
        }
        let deleted = deleted.clone();
        (self.store)
            .write(move |tx| Ok(lines::forget_deleted(tx, &deleted)))
            .await
    }

    /// What cleared, none unless any did, with the forge work it leaves.
    async fn clear_space_blockers(
        &self,
        daemon: &dyn Daemon,
        blocked: Blocked,
        lookups: &Lookups,
        (removed, deleted): (&BTreeSet<Pair>, &DeletedLines),
    ) -> Result<(Option<Cleared>, FollowUps)> {
        let mut found = Lookups::new();
        for (kind, target) in blocked.plan.targets() {
            let lookup = lookups.get(&(kind, target.clone())).cloned();
            let local = match lookup {
                Some(Lookup::Cleared(_)) => None,
                _ => {
                    (daemon
                        .queue()
                        .cleared_locally(blocked.repository.as_ref(), kind, &target))
                    .await?
                }
            };
            if let Some(found_now) = local.map(Lookup::Cleared).or(lookup) {
                found.insert((kind, target), found_now);
            }
        }
        let id = blocked.space.clone();
        let now = UnixTime::now();
        let (removed, deleted) = (removed.clone(), deleted.clone());
        (self.store)
            .write(move |tx| clear(tx, &id, &found, (&removed, &deleted), now))
            .await
    }
}

pub(super) fn blocked_plans(db: &Read<'_>) -> Result<Vec<Blocked>> {
    let plans: Vec<(SpaceId, Plan)> = (rows::every(db.state()).into_iter())
        .filter(|(_, (plan, _))| !plan.blockers.is_empty())
        .map(|(space, (plan, _))| (space, plan))
        .collect();
    let mut repositories = repositories(db, &Among::new(plans.iter().map(|(space, _)| space)))?;
    Ok((plans.into_iter())
        .map(|(space, plan)| Blocked {
            repository: repositories.remove(&space).flatten(),
            space,
            plan,
        })
        .collect())
}

fn repositories(db: &Connection, among: &Among) -> Result<HashMap<SpaceId, Option<RepositoryId>>> {
    let sql = format!(
        "SELECT id,repository_id FROM spaces WHERE {}",
        Among::condition("id")
    );
    let mut statement = db.prepare(&sql)?;
    let rows = statement.query_map([among], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Journals each. None unless any cleared, with what follows and the forge
/// work the dependencies of those that cleared take.
fn clear(
    tx: &Write<'_>,
    id: &SpaceId,
    found: &Lookups,
    gone: (&BTreeSet<Pair>, &DeletedLines),
    now: UnixTime,
) -> Result<(Option<Cleared>, FollowUps)> {
    let Some((before, _)) = stored(&tx.state(), id) else {
        return Ok((None, FollowUps::default()));
    };
    let (after, cleared) = before.clone().cleared(found, gone);
    record_cleared(tx, id, &before, after, cleared, now)
}

/// Runs in the caller's transaction: replaces the plan `before` with
/// `after`, from which the blockers `cleared` journals went. None unless
/// any did, with what follows and the forge work their dependencies take.
pub(super) fn record_cleared(
    tx: &Write<'_>,
    id: &SpaceId,
    before: &Plan,
    after: Plan,
    cleared: Vec<BlockerEvent>,
    now: UnixTime,
) -> Result<(Option<Cleared>, FollowUps)> {
    let (after, dependencies) = settle(tx, id, before, after)?;
    let (changed, written) = write(tx, id, before, after, &[], now)?;
    let follow_ups = written.and(dependencies);
    if !changed {
        return Ok((None, follow_ups));
    }
    for event in &cleared {
        crate::events::record_blocker(
            tx,
            id,
            shoal_protocol::events::EventKind::BlockerCleared,
            event,
        )?;
    }
    let cleared = (!cleared.is_empty()).then(|| Cleared {
        space: id.to_owned(),
        cleared,
    });
    Ok((cleared, follow_ups))
}
