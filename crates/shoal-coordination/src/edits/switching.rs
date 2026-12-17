use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    item_numbers::ItemNumber,
    space_names::SpaceSelector,
    threads::{Thread, ThreadNumber},
};
use shoal_store::{State, Write};

use super::{
    destination::{EditCheck, EditThread, RemoteThread},
    records,
};
use crate::{Coordination, daemon::Daemon, scope::Caller, threads::rechecks};

impl Coordination {
    pub async fn switch_thread(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        selector: &SpaceSelector,
        number: Option<ThreadNumber>,
    ) -> Result<Option<Thread>> {
        let space = daemon.spaces().space(selector).await?.id;
        let read = match number {
            Some(number) => Some(
                self.receiving_thread(daemon, caller, number, [&space])
                    .await?,
            ),
            None => None,
        };
        let selected = read.as_ref().map(EditThread::of);
        self.store
            .write(move |tx| switch(tx, &space, selected))
            .await?;
        Ok(read.map(|read| read.thread))
    }

    pub async fn current_thread(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        selector: &SpaceSelector,
    ) -> Result<Option<Thread>> {
        let space = daemon.spaces().space(selector).await?.id;
        match records::current_thread(&self.store.state(), &space) {
            Some(EditThread::Local(id)) => self.thread_by_id(id).await,
            Some(EditThread::Remote(remote)) => {
                self.selected_remote(daemon, caller, &space, remote).await
            }
            None => Ok(None),
        }
    }

    pub(super) async fn check_for_edits(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        edits: &[records::NewEdit],
    ) -> EditCheck {
        let space = &caller.space_id;
        if edits.is_empty() {
            return EditCheck::Local;
        }
        let Some(EditThread::Remote(remote)) = records::current_thread(&self.store.state(), space)
        else {
            return EditCheck::Local;
        };
        match self
            .selected_remote(daemon, caller, space, remote.clone())
            .await
        {
            Ok(Some(_)) => EditCheck::Open(remote),
            Ok(None) => EditCheck::Stale(remote),
            Err(error) => {
                crate::log!(
                    "recording edits of {space} without a thread because the remote check failed: {error:#}"
                );
                EditCheck::Unavailable
            }
        }
    }

    async fn selected_remote(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        space: &SpaceId,
        remote: RemoteThread,
    ) -> Result<Option<Thread>> {
        let read = self.thread_anywhere(daemon, caller, remote.number).await?;
        let valid = EditThread::of(&read) == EditThread::Remote(remote)
            && read.thread.is_open()
            && read.thread.has_party(space);
        Ok(valid.then_some(read.thread))
    }
}

pub(super) fn switch(tx: &Write<'_>, space: &SpaceId, thread: Option<EditThread>) -> Result<()> {
    if let Some(EditThread::Local(id)) = thread {
        rechecks::ensure_receiving(tx, id, [space])?;
    }
    records::switch(tx, space, thread)
}

/// The canonical number of the thread the agent of the space `space` works
/// for, here or on another machine.
pub fn current_thread_number(state: &State, space: &SpaceId) -> Option<ItemNumber> {
    match records::current_thread(state, space)? {
        EditThread::Local(id) => crate::threads::number_of(state, id).ok(),
        EditThread::Remote(remote) => Some(remote.number),
    }
}

/// The record ID of the thread on this machine the agent of the space
/// `space` works for.
pub fn current_local_thread(state: &State, space: &SpaceId) -> Option<i64> {
    records::current_thread(state, space)?.local()
}
