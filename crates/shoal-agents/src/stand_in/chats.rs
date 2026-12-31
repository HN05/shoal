use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_protocol::model::{Repository, Space};
use std::path::PathBuf;

use super::Recorded;
use crate::daemon::{Chats, Repositories};

impl Chats for Recorded {
    fn space_repository<'a>(
        &'a self,
        chat: &'a Space,
    ) -> BoxFuture<'a, Result<Option<Repository>>> {
        Box::pin(async move {
            match chat.repository_id() {
                Some(id) => self.repository(id).await.map(Some),
                None => Ok(None),
            }
        })
    }

    fn checkout_path<'a>(&'a self, chat: &'a Space) -> BoxFuture<'a, Result<PathBuf>> {
        let path = chat.workdir.path().to_owned();
        Box::pin(async { Ok(path) })
    }

    fn space_tmp_dir(&self, _: Option<&Repository>, _: &Space) -> Result<Option<PathBuf>> {
        Ok(None)
    }
}
