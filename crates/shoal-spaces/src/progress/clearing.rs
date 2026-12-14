//! Clearing the blockers of each space's progress: those the forge says
//! cleared, spaces done at their current HEAD or removed, and issues done in
//! a workspace of the space's repository that links them, as admission
//! decides for a launch. A failed lookup keeps its blocker and records why.
use crate::Spaces;
use crate::daemon::Daemon;
use shoal_store::{State, Write};
use std::collections::{HashMap, HashSet};

use anyhow::Result;

use super::blocker_sections::DeletedLines;
use super::issue_blockers::lines;
use super::{Plan, rows, stored, write};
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
        let blocked = blocked_plans(&self.store.state());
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
        let mut items: HashMap<ItemRef, Vec<SpaceId>> = HashMap::new();
        for (space, progress) in super::of_every_space(&self.store.state()) {
            for (_, blocker) in progress.all_blockers() {
                if !kinds.contains(&blocker.kind) {
                    continue;
                }
                let Ok(url) = blocker.target.parse::<ItemRef>() else {
                    continue;
                };
                let spaces = items.entry(url).or_default();
                if !spaces.contains(&space) {
                    spaces.push(space.clone());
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
        let blocked = blocked_plans(&self.store.state());
        let lines = lines::all(&self.store.state());
        // The claim keeps Shoal from writing the sections read until their
        // lines are forgotten, so none reads as deleted by mistake.
        let (deleted, section_claim) = self.deleted_lines(daemon, &lines).await?;
        let mut changed = Vec::new();
        let mut follow_ups = FollowUps::default();
        let mut failure = None;
        for space in blocked {
            match (self.clear_space_blockers(daemon, space, lookups)).await {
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
        // Writing a section claims its item too.
        drop(section_claim);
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

    /// What cleared, none unless any did, with what follows.
    async fn clear_space_blockers(
        &self,
        daemon: &dyn Daemon,
        blocked: Blocked,
        lookups: &Lookups,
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
        (self.store)
            .write(move |tx| clear(tx, &id, &found, now))
            .await
    }
}

pub(super) fn blocked_plans(state: &State) -> Vec<Blocked> {
    (rows::every(state).into_iter())
        .filter(|(_, (plan, _))| !plan.blockers.is_empty())
        .map(|(space, (plan, _))| Blocked {
            repository: shoal_store::spaces::repository_of(state, &space),
            space,
            plan,
        })
        .collect()
}

/// Journals each. None unless any cleared, with what follows.
fn clear(
    tx: &Write<'_>,
    id: &SpaceId,
    found: &Lookups,
    now: UnixTime,
) -> Result<(Option<Cleared>, FollowUps)> {
    let Some((before, _)) = stored(&tx.state(), id) else {
        return Ok((None, FollowUps::default()));
    };
    let (after, cleared) = before.clone().cleared(found);
    record_cleared(tx, id, &before, after, cleared, now)
}

/// Runs in the caller's transaction: replaces the plan `before` with
/// `after`, from which the blockers `cleared` journals went. None unless
/// any did, with what follows.
fn record_cleared(
    tx: &Write<'_>,
    id: &SpaceId,
    before: &Plan,
    after: Plan,
    cleared: Vec<BlockerEvent>,
    now: UnixTime,
) -> Result<(Option<Cleared>, FollowUps)> {
    let (changed, follow_ups) = write(tx, id, before, after, &[], now)?;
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
