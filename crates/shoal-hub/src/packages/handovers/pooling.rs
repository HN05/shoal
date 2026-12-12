//! Placing a space that leaves its machine, handed over or taken over: a
//! heavy agent's workspace waits in the hub's pool until a machine wins it
//! by a bid, and any other space goes where the placement policy sends it,
//! as `docs/design/hub.md#hand-over` says.
use anyhow::Result;
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::hub::{
    directory::Listed,
    packages::PackageStart,
    placement::Placing,
    pool::{PooledTask, PooledWork},
};

use crate::{Hub, daemon::Daemon, directory, time::UnixTime};

impl Hub {
    /// Where the space `space`, which leaves the machine `from` for
    /// `start`, goes among the connected machines but `from`, the hub's
    /// own standing in for the caller: to the pool where its task waits
    /// there, else to the machine the placement policy chooses; none where
    /// no machine can take it.
    pub(in crate::packages) async fn place_elsewhere(
        &self,
        daemon: &dyn Daemon,
        (from, space): (&MemberId, &SpaceId),
        start: &PackageStart,
    ) -> Result<Option<Placing>> {
        let mut request = start.request.clone();
        request.caller = self.own_member().await?;
        request.skipped.push(from.clone());
        let poolable = self.handed_over_task(from, space, start).is_some();
        self.place_for(daemon, request, poolable).await
    }

    /// Keep the task of the space `space`, which leaves the machine `from`
    /// for `start`, in the pool, unless it has one; refused for a space
    /// whose task the pool takes none of, as [`pool_task`] says.
    pub(in crate::packages) async fn pool_handover(
        &self,
        (from, space): (&MemberId, &SpaceId),
        start: &PackageStart,
    ) -> Result<()> {
        let mut task = (self.handed_over_task(from, space, start))
            .ok_or_else(|| anyhow::anyhow!("the pool takes no task of space {space}"))?;
        // The hub's machine stands in for the caller, as it does to place it.
        task.request.caller = self.own_member().await?;
        let now = UnixTime::now();
        (self.store)
            .write(move |tx| crate::pool::keep_handover(tx, &task, now))
            .await?;
        self.pool_changed();
        Ok(())
    }

    /// Whether the pool keeps the task of the space `space`.
    pub(in crate::packages) fn pools(&self, space: &SpaceId) -> bool {
        crate::pool::pooled(&self.store.state(), space)
    }

    /// The pool's task of the space `space`, which leaves `from` for
    /// `start`, as the directory lists the space.
    fn handed_over_task(
        &self,
        from: &MemberId,
        space: &SpaceId,
        start: &PackageStart,
    ) -> Option<PooledTask> {
        let listed = directory::listed_spaces(&self.store.state());
        let listed = listed.iter().find(|listed| &listed.space.id == space)?;
        pool_task(listed, from, start, UnixTime::now())
    }
}

/// The pool's task of the space `listed`, which leaves the machine `from`
/// for `start` at `now`: a workspace of a repository with an origin, as a
/// pooled start is. None for a chat or a space outside such a repository,
/// which placement sends to a machine at once.
pub(super) fn pool_task(
    listed: &Listed,
    from: &MemberId,
    start: &PackageStart,
    now: UnixTime,
) -> Option<PooledTask> {
    let space = &listed.space;
    space.worktree.as_ref()?;
    start.request.origin.as_ref()?;
    Some(PooledTask {
        space: space.id.clone(),
        number: space.number,
        name: space.name.clone(),
        parent: space.parent.clone(),
        repository: space.repository.clone(),
        // Its machine's record links them, until another imports it.
        issues: Vec::new(),
        request: start.request.clone(),
        priority: start.rank.priority,
        queued_at: now,
        work: PooledWork::Handover {
            from: from.clone(),
            rank: start.rank,
        },
        assignees: Vec::new(),
    })
}

#[cfg(test)]
mod tests;
