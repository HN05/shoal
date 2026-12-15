//! Saying who made an edit and which thread it is for. An edit belongs to
//! at most one thread, an open one its space takes part in.
use crate::{Coordination, daemon::Daemon};
use anyhow::{Result, ensure};
use shoal_daemon_base::callers::reach::Question;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::approvals::OutsideReach;
use shoal_protocol::{
    edits::{Edit, EditAuthor, EditNumber},
    space_names::SpaceSelector,
    threads::{Thread, ThreadNumber},
};

use super::{destination::EditThread, records};
use crate::scope::Caller;
use crate::threads::{LocatedThread, rechecks};
use shoal_store::Write;

impl Coordination {
    /// The edits `numbers` names, of the space `space`, else `caller`'s,
    /// for a bare number, are its agent's, and with `thread` for it.
    pub async fn claim_edits(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        space: Option<&SpaceSelector>,
        numbers: &[EditNumber],
        thread: Option<ThreadNumber>,
    ) -> Result<Vec<Edit>> {
        let named = self.named_edits(daemon, caller, space, numbers).await?;
        let thread = match thread {
            Some(number) => {
                let read = self
                    .receiving_thread(daemon, caller, number, spaces(&named))
                    .await?;
                Some(EditThread::of(&read))
            }
            None => None,
        };
        (self.store)
            .write(move |tx| claim(tx, &named, thread))
            .await
    }

    /// The edits `numbers` names are someone else's, for no thread.
    pub async fn unclaim_edits(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        space: Option<&SpaceSelector>,
        numbers: &[EditNumber],
    ) -> Result<Vec<Edit>> {
        let named = self.named_edits(daemon, caller, space, numbers).await?;
        (self.store).write(move |tx| unclaim(tx, &named)).await
    }

    /// Put the edits `numbers` names into the thread `number`, out of
    /// any other.
    pub async fn add_edits(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        number: ThreadNumber,
        space: Option<&SpaceSelector>,
        numbers: &[EditNumber],
    ) -> Result<Vec<Edit>> {
        let named = self.named_edits(daemon, caller, space, numbers).await?;
        let read = self
            .receiving_thread(daemon, caller, number, spaces(&named))
            .await?;
        let thread = EditThread::of(&read);
        (self.store).write(move |tx| add(tx, &named, thread)).await
    }

    /// Take the edits `numbers` names out of the thread `number`, which
    /// each must be in.
    pub async fn remove_edits(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        number: ThreadNumber,
        space: Option<&SpaceSelector>,
        numbers: &[EditNumber],
    ) -> Result<Vec<Edit>> {
        let named = self.named_edits(daemon, caller, space, numbers).await?;
        let label = self.thread_number(daemon, caller, number).await?;
        let read = self.thread_anywhere(daemon, caller, label).await?;
        let id = EditThread::of(&read);
        (self.store)
            .write(move |tx| remove(tx, &named, id, &label.thread().to_string()))
            .await
    }

    /// From now on the edits of the space `selector`'s agent are for the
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
            Some(number) => {
                let thread = self.readable_thread(daemon, caller, number).await?;
                rechecks::ensure_receives(&thread, [&space])?;
                Some(thread)
            }
            None => None,
        };
        let id = thread.as_ref().map(|thread| thread.id);
        (self.store).write(move |tx| switch(tx, &space, id)).await?;
        Ok(thread)
    }

    /// The thread the edits of the space `selector`'s agent are for now.
    pub async fn current_thread(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
    ) -> Result<Option<Thread>> {
        let space = daemon.spaces().space(selector).await?.id;
        let Some(id) = records::current_thread(&self.store.state(), &space) else {
            return Ok(None);
        };
        self.thread_by_id(id).await
    }

    /// The space and number of each edit `numbers` names for `caller`:
    /// a bare number of `space`, else of the caller's own, and a full one
    /// of the space numbered so, each a space the caller's scope reaches.
    pub async fn named_edits(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        space: Option<&SpaceSelector>,
        numbers: &[EditNumber],
    ) -> Result<Vec<(SpaceId, u32)>> {
        // Space 0, the root, numbers no edits of its own.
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
                "edit {number} is in {}, which your scope does not reach",
                space.name
            );
            checks.push(
                self.ensure_reaches_named(daemon, caller, &space.id, message, Question::Control)
                    .await,
            );
            named.push((space.id, number));
        }
        OutsideReach::together(checks)?;
        Ok(named)
    }

    /// The thread `number` names for `caller`, which may receive edits of
    /// `spaces`: an open one each takes part in.
    async fn receiving_thread(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        number: ThreadNumber,
        spaces: impl IntoIterator<Item = &SpaceId>,
    ) -> Result<LocatedThread> {
        let number = self.thread_number(daemon, caller, number).await?;
        let read = self.thread_anywhere(daemon, caller, number).await?;
        rechecks::ensure_receives(&read.thread, spaces)?;
        Ok(read)
    }
}

/// Make the edits `named` the agent's, and for `thread` when it names
/// one, which must still take them.
pub(super) fn claim(
    tx: &Write<'_>,
    named: &[(SpaceId, u32)],
    thread: Option<EditThread>,
) -> Result<Vec<Edit>> {
    if let Some(EditThread::Local(thread)) = thread {
        rechecks::ensure_receiving(tx, thread, spaces(named))?;
    }
    restate(tx, records::named(&tx.read(), named)?, |edit| {
        edit.author = EditAuthor::Agent;
        if thread.is_some() {
            edit.thread.clone_from(&thread);
        }
    })
}

/// Make the edits `named` someone else's, for no thread.
fn unclaim(tx: &Write<'_>, named: &[(SpaceId, u32)]) -> Result<Vec<Edit>> {
    restate(tx, records::named(&tx.read(), named)?, |edit| {
        edit.author = EditAuthor::Others;
        edit.thread = None;
    })
}

/// Put the edits `named` into `thread`, which must still take them, out
/// of any other.
pub(super) fn add(
    tx: &Write<'_>,
    named: &[(SpaceId, u32)],
    thread: EditThread,
) -> Result<Vec<Edit>> {
    if let EditThread::Local(id) = thread {
        rechecks::ensure_receiving(tx, id, spaces(named))?;
    }
    restate(tx, records::named(&tx.read(), named)?, |edit| {
        edit.thread = Some(thread.clone());
    })
}

/// Take the edits `named`, which each must be in the thread `thread`,
/// labelled `label`, out of it.
fn remove(
    tx: &Write<'_>,
    named: &[(SpaceId, u32)],
    thread: EditThread,
    label: &str,
) -> Result<Vec<Edit>> {
    let found = records::named(&tx.read(), named)?;
    ensure!(
        found
            .iter()
            .all(|edit| edit.thread.as_ref() == Some(&thread)),
        "an edit named is not in thread {label}"
    );
    restate(tx, found, |edit| edit.thread = None)
}

/// Change each of `edits` as `change` does, and record what changed; the
/// edits as they are then.
fn restate(
    tx: &Write<'_>,
    mut edits: Vec<records::Recorded>,
    change: impl FnMut(&mut records::Recorded),
) -> Result<Vec<Edit>> {
    edits.iter_mut().for_each(change);
    records::restate(tx, &edits);
    records::protocol(&tx.read(), &edits)
}

/// The edits of the space `space`'s agent are for `thread` from now on,
/// which must still take them, or for none.
pub(super) fn switch(tx: &Write<'_>, space: &SpaceId, thread: Option<i64>) -> Result<()> {
    if let Some(thread) = thread {
        rechecks::ensure_receiving(tx, thread, [space])?;
    }
    records::switch(tx, space, thread)
}

/// The spaces of the edits `named`.
fn spaces(named: &[(SpaceId, u32)]) -> impl Iterator<Item = &SpaceId> {
    named.iter().map(|(space, _)| space)
}
