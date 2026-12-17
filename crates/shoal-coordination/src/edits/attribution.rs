//! An edit belongs to at most one thread, an open one its space takes part
//! in.
use crate::{Coordination, daemon::Daemon};
use anyhow::{Result, ensure};
use shoal_daemon_base::callers::reach::Question;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::approvals::OutsideReach;
use shoal_protocol::{
    edits::{Edit, EditAuthor, EditNumber},
    space_names::SpaceSelector,
    threads::ThreadNumber,
};

use super::{destination::EditThread, records};
use crate::scope::Caller;
use crate::threads::{LocatedThread, rechecks};
use shoal_store::Write;

impl Coordination {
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

    pub(super) async fn receiving_thread(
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

fn unclaim(tx: &Write<'_>, named: &[(SpaceId, u32)]) -> Result<Vec<Edit>> {
    restate(tx, records::named(&tx.read(), named)?, |edit| {
        edit.author = EditAuthor::Others;
        edit.thread = None;
    })
}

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

fn restate(
    tx: &Write<'_>,
    mut edits: Vec<records::Recorded>,
    change: impl FnMut(&mut records::Recorded),
) -> Result<Vec<Edit>> {
    edits.iter_mut().for_each(change);
    records::restate(tx, &edits);
    records::protocol(&tx.read(), &edits)
}

fn spaces(named: &[(SpaceId, u32)]) -> impl Iterator<Item = &SpaceId> {
    named.iter().map(|(space, _)| space)
}
