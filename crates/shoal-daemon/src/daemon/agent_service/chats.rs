//! Where chats run, and the repositories they belong to.
use crate::daemon::Manager;
use crate::model::Repository;
use crate::model::Space;
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_agents::daemon::Chats;
use std::path::PathBuf;

impl Chats for Manager {
    fn space_repository<'a>(
        &'a self,
        chat: &'a Space,
    ) -> BoxFuture<'a, Result<Option<Repository>>> {
        Box::pin(self.spaces.space_repository(self, chat))
    }

    fn checkout_path<'a>(&'a self, chat: &'a Space) -> BoxFuture<'a, Result<PathBuf>> {
        Box::pin(self.spaces.checkout_path(self, chat))
    }

    fn space_tmp_dir(
        &self,
        repository: Option<&Repository>,
        chat: &Space,
    ) -> Result<Option<PathBuf>> {
        self.spaces.space_tmp_dir(repository, chat)
    }
}
