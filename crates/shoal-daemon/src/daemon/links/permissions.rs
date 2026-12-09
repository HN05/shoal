//! The spaces a scoped caller reaches and the permission it acts with, as
//! links ask for them.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::callers::reach::Question;
use shoal_daemon_base::permitted_actions::Action;
use shoal_links::daemon::{Permissions, Scope};

use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};

use crate::{
    config::permissions::{self, PermissionKey},
    daemon::{Manager, scope::Caller},
};

impl Scope for Manager {
    fn control_root<'a>(&'a self, caller: &'a Caller) -> BoxFuture<'a, Result<Option<SpaceId>>> {
        Box::pin(
            self.coordination
                .reach_root(self, caller, Question::Control),
        )
    }

    fn controls<'a>(&'a self, caller: &'a Caller, id: &'a SpaceId) -> BoxFuture<'a, Result<bool>> {
        Box::pin(
            self.coordination
                .reaches(self, caller, id, Question::Control),
        )
    }
}

impl Permissions for Manager {
    fn authorize_action<'a>(
        &'a self,
        caller: &'a Caller,
        action: Action,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.coordination.authorize_action(self, caller, action))
    }

    fn authorize_actions<'a>(
        &'a self,
        caller: &'a Caller,
        actions: Vec<Action>,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.coordination.authorize_actions(self, caller, actions))
    }

    fn caller_permissions<'a>(
        &'a self,
        caller: &'a Caller,
        repository: Option<&'a RepositoryId>,
    ) -> BoxFuture<'a, Result<permissions::Permissions>> {
        Box::pin(
            self.coordination
                .caller_permissions(self, caller, repository),
        )
    }

    fn refuse_denied<'a>(
        &'a self,
        caller: &'a Caller,
        key: PermissionKey,
        repository: Option<&'a RepositoryId>,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(
            self.coordination
                .refuse_denied(self, caller, key, repository),
        )
    }
}
