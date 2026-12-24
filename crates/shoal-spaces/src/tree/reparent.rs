mod decide;
pub(crate) mod passing_on;
mod report;

use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::Result;
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_store::{Read, State, Write};

use super::Parent;
use crate::alerting::Alerting;
use crate::follow_ups::{FollowUp, FollowUps};
use crate::scope::Caller;
use crate::{model::Reparented, model::SpaceRef, removing::Removing};
use decide::{Change, Hold, Placement};
use shoal_core::repository::ChildRepository;
use shoal_protocol::space_names::SpaceSelector;

impl Spaces {
    pub async fn reparent(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        parent: &SpaceId,
        by: &SpaceId,
    ) -> Result<Reparented> {
        if !parent.is_root() && self.find_space(parent).await?.is_none() {
            self.ensure_parent_elsewhere_takes(daemon, id, parent)
                .await?;
        }
        let wanted = self.parent_link(daemon, parent.clone()).await?;
        let held = [self.space_removals.clone(), self.completed_owners.clone()];
        let (moving, by) = (id.clone(), by.clone());
        let alerting = self.alerting(daemon).await;
        let (reparented, follow_ups) = (self.store)
            .write(move |tx| reparent(tx, &alerting, &moving, (&wanted, &held), &by))
            .await?;
        if let Err(error) = self.follow_up(daemon, follow_ups).await {
            crate::log!("what follows the reparent of {id} failed: {error:#}");
        }
        Ok(reparented)
    }

    pub async fn reparent_space(
        &self,
        daemon: &dyn Daemon,
        space: &SpaceSelector,
        parent: &SpaceSelector,
        caller: &Caller,
    ) -> Result<Reparented> {
        let id = self.select_space_id(space).await?;
        let parent = self.parent_id(daemon, parent).await?;
        self.reparent(daemon, &id, &parent, &caller.space_id).await
    }

    async fn ensure_parent_elsewhere_takes(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        parent: &SpaceId,
    ) -> Result<()> {
        let repository = repository_of(&self.store.state(), id);
        daemon
            .hub()
            .ensure_parent_elsewhere(
                Some(id),
                ChildRepository::Local(repository.as_ref()),
                parent,
            )
            .await
    }
}

fn reparent(
    tx: &Write<'_>,
    alerting: &Alerting,
    id: &SpaceId,
    (wanted, held): (&Parent, &[Removing; 2]),
    by: &SpaceId,
) -> Result<(Reparented, FollowUps)> {
    let placement = placement(&tx.read(), id, wanted, held)?;
    let from = shoal_store::parent_records::named_parent(&tx.state(), id);
    let change = decide::decide(&placement)?;
    let mut follow_ups = FollowUps::default();
    if change == Change::Reparent {
        super::place_below(tx, repository_of(&tx.state(), id).as_ref(), id, wanted)?;
        let passing = passing_on::record(tx, id);
        follow_ups = FollowUps::call(FollowUp::PassOnMoved(passing));
    }
    let reparented = Reparented {
        space: shoal_store::tree::space_ref_of(&tx.state(), id)
            .ok_or_else(|| anyhow::anyhow!("space {id} no longer exists"))?,
        from: from.unwrap_or_else(|| named_by_id(placement.current)),
        to: shoal_store::parent_records::named_parent(&tx.state(), id)
            .unwrap_or_else(|| named_by_id(placement.wanted)),
        changed: change == Change::Reparent,
    };
    let told = report::tell_of_move(tx, alerting, &reparented, by)?;
    Ok((reparented, follow_ups.and(told)))
}

fn placement(
    db: &Read<'_>,
    id: &SpaceId,
    wanted: &Parent,
    held: &[Removing; 2],
) -> Result<Placement> {
    let wanted_exists =
        wanted.elsewhere.is_some() || shoal_store::spaces::exists(db.state(), &wanted.id);
    let above = shoal_store::tree::ancestors(db.state(), id);
    let machine_work = above.iter().any(|space| space.id.is_system());
    let current = super::parent_id(db.state(), id)?;
    let involved = [id, &current, &wanted.id];
    let mut holds = Vec::new();
    if super::reserved_by_removal(held, involved.into_iter()) {
        holds.push(Hold::Removal);
    }
    for space in involved {
        if crate::spaces::export::records::taken::moving(db.state(), space) {
            holds.push(Hold::Move);
        }
    }
    Ok(Placement {
        machine_work,
        current,
        wanted: wanted.id.clone(),
        wanted_exists,
        holds,
    })
}

fn repository_of(state: &State, id: &SpaceId) -> Option<RepositoryId> {
    shoal_store::spaces::repository_of(state, id)
}

fn named_by_id(id: SpaceId) -> SpaceRef {
    SpaceRef {
        name: id.to_string().into(),
        id,
        worktree: None,
    }
}

#[cfg(test)]
mod tests;
