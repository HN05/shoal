use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    space_names::SpaceSelector,
    threads::{Thread, ThreadNumber},
};
use shoal_store::Write;

use super::{
    destination::{EditThread, RemoteThread},
    records,
};
use crate::{Coordination, daemon::Daemon, refusal::Reason, scope::Caller, threads::rechecks};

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

    pub(super) async fn remote_for_edits(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        edits: &[records::NewEdit],
    ) -> Option<RemoteThread> {
        let space = &caller.space_id;
        if edits.is_empty() {
            return None;
        }
        let Some(EditThread::Remote(remote)) = records::current_thread(&self.store.state(), space)
        else {
            return None;
        };
        match self
            .selected_remote(daemon, caller, space, remote.clone())
            .await
        {
            Ok(Some(_)) => Some(remote),
            Ok(None) => None,
            Err(error) => {
                crate::log!(
                    "recording edits of {space} without a thread because the remote check failed: {error:#}"
                );
                None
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
        let read = self.thread_anywhere(daemon, caller, remote.number).await;
        let selected = EditThread::Remote(remote);
        match read {
            Ok(read)
                if EditThread::of(&read) == selected
                    && read.thread.is_open()
                    && read.thread.has_party(space) =>
            {
                return Ok(Some(read.thread));
            }
            Ok(_) => {}
            Err(error) if Reason::of(&error) == Some(Reason::NotFound) => {}
            Err(error) => return Err(error),
        }
        self.clear_if_selected(space.clone(), selected).await?;
        Ok(None)
    }

    async fn clear_if_selected(&self, space: SpaceId, selected: EditThread) -> Result<()> {
        self.store
            .write(move |tx| {
                if records::current_thread(&tx.state(), &space) == Some(selected) {
                    records::switch(tx, &space, None)?;
                }
                Ok(())
            })
            .await
    }
}

pub(super) fn switch(tx: &Write<'_>, space: &SpaceId, thread: Option<EditThread>) -> Result<()> {
    if let Some(EditThread::Local(id)) = thread {
        rechecks::ensure_receiving(tx, id, [space])?;
    }
    records::switch(tx, space, thread)
}
