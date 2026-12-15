use crate::{
    Spaces,
    daemon::Daemon,
    model::{Located, RemovedSpace, SpaceRef},
    scope::{Caller, Requester},
};
use anyhow::{Context, Result};
use shoal_core::repository::ChildRepository;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;

impl Spaces {
    pub async fn restore_candidate(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        parent: Option<&SpaceSelector>,
        caller: &Caller,
    ) -> Result<RemovedSpace> {
        if let Some(named) = parent
            && let Some(takeover) = self.takeover(daemon, selector).await?
        {
            self.ensure_takeover_allowed(daemon, caller, selector, parent)
                .await?;
            return self
                .takeover_candidate(daemon, takeover, named, caller)
                .await;
        }
        let removed = self.restorable_space(daemon, selector).await?;
        if let Some(parent) = parent {
            self.chosen_parent_for(daemon, &removed, parent).await?;
        }
        Ok(removed)
    }

    async fn chosen_parent_for(
        &self,
        daemon: &dyn Daemon,
        removed: &RemovedSpace,
        named: &SpaceSelector,
    ) -> Result<SpaceRef> {
        self.chosen_parent(
            daemon,
            named,
            ChildRepository::Local(removed.repository_id.as_ref()),
            Some(&removed.space_id),
        )
        .await
    }

    pub(super) async fn chosen_parent(
        &self,
        daemon: &dyn Daemon,
        named: &SpaceSelector,
        repository: ChildRepository<'_>,
        child: Option<&SpaceId>,
    ) -> Result<SpaceRef> {
        if named.selects_root() {
            return Ok(SpaceRef::root());
        }
        match self.space_anywhere(daemon, named).await? {
            Located::Here(parent) => {
                let state = self.store.state();
                crate::tree::ensure_restore_parent_free(
                    &state,
                    &parent.id,
                    &self.space_removals,
                    &self.completed_owners,
                )?;
                crate::tree::ensure_child_allowed(
                    &state,
                    repository.local_id(),
                    child,
                    &parent.id,
                )?;
                Ok(parent.space_ref())
            }
            Located::Elsewhere { space, .. } => {
                let id = &space.space.id;
                daemon
                    .hub()
                    .ensure_parent_elsewhere(child, repository, id)
                    .await?;
                daemon
                    .hub()
                    .space_elsewhere(id)
                    .await
                    .context("the parent no longer exists")
            }
        }
    }

    pub(super) async fn restored_parent(
        &self,
        daemon: &dyn Daemon,
        removed: &RemovedSpace,
        chosen: Option<&SpaceSelector>,
        caller: &Caller,
        warnings: &mut Vec<String>,
    ) -> Result<SpaceId> {
        if let Some(named) = chosen {
            return Ok(self.chosen_parent_for(daemon, removed, named).await?.id);
        }
        let parent = &removed.parent;
        if parent.id.is_root() {
            return Ok(SpaceId::root());
        }
        let (repository, space) = (removed.repository_id.clone(), removed.space_id.clone());
        let elsewhere = self.find_space(&parent.id).await?.is_none()
            && daemon.hub().space_elsewhere(&parent.id).await.is_some();
        let taken = match elsewhere {
            true => {
                (daemon.hub().ensure_parent_elsewhere(
                    Some(&space),
                    ChildRepository::Local(repository.as_ref()),
                    &parent.id,
                ))
                .await
            }
            false => {
                let state = self.store.state();
                crate::tree::ensure_parent(&state, repository.as_ref(), &space, &parent.id)
            }
        };
        match taken {
            Ok(()) => Ok(parent.id.clone()),
            Err(error) if !caller.restores_at_top_level() => Err(error.context(format!(
                "{} goes below {} only, which cannot take it",
                removed.name, parent.name
            ))),
            Err(error) => {
                warnings.push(format!(
                    "{} opens at the top level, since its parent {} ({}) cannot take it: \
                     {error:#}; `shoal reparent` moves it below another space",
                    removed.name, parent.name, parent.id
                ));
                Ok(SpaceId::root())
            }
        }
    }
}
