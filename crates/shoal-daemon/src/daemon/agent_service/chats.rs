//! Where chats run, and the repositories they belong to.
use crate::daemon::Manager;
use crate::model::Repository;
use crate::model::Space;
use crate::model::Workspace;
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_agents::daemon::Chats;
use shoal_protocol::space_names::SpaceSelector;
use std::path::PathBuf;

impl Chats for Manager {
    fn chat_workspace<'a>(
        &'a self,
        selector: &'a SpaceSelector,
    ) -> BoxFuture<'a, Result<Workspace>> {
        Box::pin(self.spaces.chat_workspace(self, selector))
    }

    fn chat_repository<'a>(&'a self, chat: &'a Space) -> BoxFuture<'a, Result<Option<Repository>>> {
        Box::pin(self.spaces.chat_repository(self, chat))
    }

    fn chat_checkout_path<'a>(&'a self, chat: &'a Space) -> BoxFuture<'a, Result<PathBuf>> {
        Box::pin(self.spaces.chat_checkout_path(self, chat))
    }

    fn chat_tmp_dir(
        &self,
        repository: Option<&Repository>,
        chat: &Space,
    ) -> Result<Option<PathBuf>> {
        self.spaces.chat_tmp_dir(repository, chat)
    }
}
