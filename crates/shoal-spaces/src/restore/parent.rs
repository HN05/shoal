use crate::{
    Spaces,
    daemon::Daemon,
    model::RemovedSpace,
    scope::{Caller, Requester},
};
use anyhow::Result;
use shoal_ids::space_ids::SpaceId;

impl Spaces {
    /// The recorded parent while it exists and takes the space, as a start
    /// places a child, or runs on another joined machine. Otherwise none,
    /// with a warning naming the parent. A scoped `caller` restores only
    /// below the recorded parent, within its scope, so it gets a refusal
    /// instead.
    pub(super) async fn restored_parent(
        &self,
        daemon: &dyn Daemon,
        removed: &RemovedSpace,
        caller: &Caller,
        warnings: &mut Vec<String>,
    ) -> Result<SpaceId> {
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
                    repository.as_ref(),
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
