use std::sync::atomic::Ordering;

use anyhow::{Context, Result, ensure};
use futures_util::future::BoxFuture;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;

use super::Recorded;
use crate::daemon::Spaces;
use crate::model::{Space, Workspace};

impl Spaces for Recorded {
    fn workspace<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, Result<Workspace>> {
        Box::pin(async move {
            let space = Spaces::selected_space(self, selector).await?;
            ensure!(
                !self.in_chat.load(Ordering::Relaxed),
                "{} is a chat",
                space.name
            );
            Ok(self.workspace.clone())
        })
    }

    fn workspace_by_id<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Workspace>> {
        Box::pin(async move { Spaces::workspace(self, &SpaceSelector::id(id)).await })
    }

    fn space<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Space>> {
        Box::pin(async move {
            let found = (*id == self.workspace.id).then(|| self.workspace.clone().into());
            found.with_context(|| format!("no space {id}"))
        })
    }

    fn selected_space<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, Result<Space>> {
        Box::pin(async move {
            let chat = self.chat.lock().unwrap().clone();
            if let Some(chat) = chat.filter(|chat| *selector == SpaceSelector::id(&chat.id)) {
                return Ok(chat);
            }
            let selected = *selector == SpaceSelector::id(&self.workspace.id);
            selected
                .then(|| self.workspace.clone().into())
                .with_context(|| format!("no space {selector}"))
        })
    }

    fn pull_owner<'a>(
        &'a self,
        _: &'a shoal_ids::repository_ids::RepositoryId,
        _: &'a crate::forge::PullRequest,
    ) -> BoxFuture<'a, Result<Option<Workspace>>> {
        Box::pin(async { Ok(None) })
    }
}
