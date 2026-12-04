//! Where the chats a test records run.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_protocol::model::{Repository, Space, Workspace};
use shoal_protocol::space_names::SpaceSelector;
use std::path::PathBuf;

use super::Recorded;
use crate::daemon::{Chats, Repositories};

impl Chats for Recorded {
    fn chat_repository<'a>(&'a self, chat: &'a Space) -> BoxFuture<'a, Result<Option<Repository>>> {
        Box::pin(async move {
            match chat.repository_id() {
                Some(id) => self.repository(id).await.map(Some),
                None => Ok(None),
            }
        })
    }

    /// The directory the chat's record says it runs in.
    fn chat_checkout_path<'a>(&'a self, chat: &'a Space) -> BoxFuture<'a, Result<PathBuf>> {
        let path = chat.workdir.path().to_owned();
        Box::pin(async { Ok(path) })
    }

    fn chat_workspace<'a>(
        &'a self,
        selector: &'a SpaceSelector,
    ) -> BoxFuture<'a, Result<Workspace>> {
        Absent.chat_workspace(selector)
    }

    /// No temporary directory of the chat's own.
    fn chat_tmp_dir(&self, _: Option<&Repository>, _: &Space) -> Result<Option<PathBuf>> {
        Ok(None)
    }
}
