//! Saying who made a change and which thread it is for. A change belongs to
//! at most one thread, an open one its space takes part in.
use crate::{Coordination, daemon::Daemon};
use anyhow::{Result, ensure};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::approvals::OutsideReach;
use shoal_protocol::{
    changes::{Change, ChangeAuthor, ChangeNumber},
    space_names::SpaceSelector,
    threads::{Thread, ThreadNumber},
};

use super::records;
use crate::scope::Caller;
use crate::threads::rechecks;
use shoal_store::Write;

impl Coordination {
    /// The changes `numbers` names, of the space `space`, else `caller`'s,
    /// for a bare number, are its agent's, and with `thread` for it.
    pub async fn claim_changes(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        space: Option<&SpaceSelector>,
        numbers: &[ChangeNumber],
        thread: Option<ThreadNumber>,
    ) -> Result<Vec<Change>> {
        let named = self.named_changes(daemon, caller, space, numbers).await?;
        let thread = match thread {
            Some(number) => Some(
                self.receiving_thread(daemon, caller, number, spaces(&named))
                    .await?
                    .id,
            ),
            None => None,
        };
        (self.store)
            .write(move |tx| claim(tx, &named, thread))
            .await
    }

    /// The changes `numbers` names are someone else's, for no thread.
    pub async fn unclaim_changes(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        space: Option<&SpaceSelector>,
        numbers: &[ChangeNumber],
    ) -> Result<Vec<Change>> {
        let named = self.named_changes(daemon, caller, space, numbers).await?;
        (self.store)
            .write(move |tx| {
                let ids = ids(records::named(tx, &named)?);
                records::set_author(tx, &ids, ChangeAuthor::Others)?;
                records::set_thread(tx, &ids, None)?;
                records::of_ids(tx, &ids)
            })
            .await
    }

    /// Put the changes `numbers` names into the thread `number`, out of
    /// any other.
    pub async fn add_changes(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        number: ThreadNumber,
        space: Option<&SpaceSelector>,
        numbers: &[ChangeNumber],
    ) -> Result<Vec<Change>> {
        let named = self.named_changes(daemon, caller, space, numbers).await?;
        let thread = self
            .receiving_thread(daemon, caller, number, spaces(&named))
            .await?
            .id;
        (self.store).write(move |tx| add(tx, &named, thread)).await
    }

    /// Take the changes `numbers` names out of the thread `number`, which
    /// each must be in.
    pub async fn remove_changes(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        number: ThreadNumber,
        space: Option<&SpaceSelector>,
        numbers: &[ChangeNumber],
    ) -> Result<Vec<Change>> {
        let named = self.named_changes(daemon, caller, space, numbers).await?;
        let thread = self.readable_thread(daemon, caller, number).await?;
        let (id, label) = (thread.id, thread.number);
        (self.store)
            .write(move |tx| {
                let found = records::named(tx, &named)?;
                ensure!(
                    found.iter().all(|(_, thread)| *thread == Some(id)),
                    "a change named is not in thread {label}"
                );
                let ids = ids(found);
                records::set_thread(tx, &ids, None)?;
                records::of_ids(tx, &ids)
            })
            .await
    }

    /// From now on the changes of the space `selector`'s agent are for the
    /// thread `number`, an open one the space takes part in, or for none;
    /// the thread they are for.
    pub async fn switch_thread(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        selector: &SpaceSelector,
        number: Option<ThreadNumber>,
    ) -> Result<Option<Thread>> {
        let space = daemon.spaces().space(selector).await?.id;
        let thread = match number {
            Some(number) => Some(
                self.receiving_thread(daemon, caller, number, [&space])
                    .await?,
            ),
            None => None,
        };
        let id = thread.as_ref().map(|thread| thread.id);
        (self.store).write(move |tx| switch(tx, &space, id)).await?;
        Ok(thread)
    }

    /// The thread the changes of the space `selector`'s agent are for now.
    pub async fn current_thread(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
    ) -> Result<Option<Thread>> {
        let space = daemon.spaces().space(selector).await?.id;
        let Some(id) = (self.store)
            .read(move |tx| records::current_thread(tx, &space))
            .await?
        else {
            return Ok(None);
        };
        self.thread_by_id(id).await
    }

    /// The space and number of each change `numbers` names for `caller`:
    /// a bare number of `space`, else of the caller's own, and a full one
    /// of the space numbered so, each a space the caller's scope reaches.
    pub async fn named_changes(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        space: Option<&SpaceSelector>,
        numbers: &[ChangeNumber],
    ) -> Result<Vec<(SpaceId, u32)>> {
        // Space 0, the root, numbers no changes of its own.
        let own = match space {
            Some(selector) => Some(daemon.spaces().space(selector).await?.number),
            None => daemon
                .spaces()
                .find_space(&caller.space_id)
                .await?
                .map(|space| space.number),
        };
        // Every space outside the scope is refused together, so that the
        // command asks to reach them at once.
        let (mut named, mut checks) = (Vec::new(), Vec::new());
        for number in numbers {
            let (space, number) = number.resolve(own)?;
            let space = daemon.spaces().space(&SpaceSelector::Number(space)).await?;
            let message = format!(
                "change {number} is in {}, which your scope does not reach",
                space.name
            );
            checks.push(
                self.ensure_reaches_named(daemon, caller, &space.id, message)
                    .await,
            );
            named.push((space.id, number));
        }
        OutsideReach::together(checks)?;
        Ok(named)
    }

    /// The thread `number` names for `caller`, which may receive changes of
    /// `spaces`: an open one each takes part in.
    async fn receiving_thread(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        number: ThreadNumber,
        spaces: impl IntoIterator<Item = &SpaceId>,
    ) -> Result<Thread> {
        let thread = self.readable_thread(daemon, caller, number).await?;
        rechecks::ensure_receives(&thread, spaces)?;
        Ok(thread)
    }
}

/// Make the changes `named` the agent's, and for `thread` when it names
/// one, which must still take them.
pub(super) fn claim(
    tx: &Write<'_>,
    named: &[(SpaceId, u32)],
    thread: Option<i64>,
) -> Result<Vec<Change>> {
    if let Some(thread) = thread {
        rechecks::ensure_receiving(tx, thread, spaces(named))?;
    }
    let ids = ids(records::named(tx, named)?);
    records::set_author(tx, &ids, ChangeAuthor::Agent)?;
    if thread.is_some() {
        records::set_thread(tx, &ids, thread)?;
    }
    records::of_ids(tx, &ids)
}

/// Put the changes `named` into `thread`, which must still take them, out
/// of any other.
pub(super) fn add(tx: &Write<'_>, named: &[(SpaceId, u32)], thread: i64) -> Result<Vec<Change>> {
    rechecks::ensure_receiving(tx, thread, spaces(named))?;
    let ids = ids(records::named(tx, named)?);
    records::set_thread(tx, &ids, Some(thread))?;
    records::of_ids(tx, &ids)
}

/// The changes of the space `space`'s agent are for `thread` from now on,
/// which must still take them, or for none.
pub(super) fn switch(tx: &Write<'_>, space: &SpaceId, thread: Option<i64>) -> Result<()> {
    if let Some(thread) = thread {
        rechecks::ensure_receiving(tx, thread, [space])?;
    }
    records::switch(tx, space, thread)
}

/// The spaces of the changes `named`.
fn spaces(named: &[(SpaceId, u32)]) -> impl Iterator<Item = &SpaceId> {
    named.iter().map(|(space, _)| space)
}

/// The IDs of `found` changes, with the threads they were for.
fn ids(found: Vec<(i64, Option<i64>)>) -> Vec<i64> {
    found.into_iter().map(|(id, _)| id).collect()
}
