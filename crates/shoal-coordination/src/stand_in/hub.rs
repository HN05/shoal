//! The hub, for the tests whose spaces are all on this machine.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::config::permissions::Permissions;
use shoal_protocol::hub::directory::HubView;
use shoal_protocol::scope_tokens::ScopeToken;

use crate::daemon::{Hub, Reported};
use crate::scope::Caller;

/// A machine in no hub: no other machine runs a space, or reports one
/// above this machine's, a decider there or their permissions.
pub(crate) struct Alone;

impl Hub for Alone {
    fn vouched_caller(&self, token: &ScopeToken) -> Option<Caller> {
        Absent.vouched_caller(token)
    }

    fn runs_elsewhere<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, bool> {
        Box::pin(async { false })
    }

    fn ancestors_elsewhere<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, Vec<SpaceId>> {
        Box::pin(async { Vec::new() })
    }

    fn reached_through_elsewhere<'a>(&'a self, root: &'a SpaceId) -> BoxFuture<'a, Vec<SpaceId>> {
        Absent.reached_through_elsewhere(root)
    }

    fn reaches_elsewhere<'a>(
        &'a self,
        caller: &'a Caller,
        id: &'a SpaceId,
    ) -> BoxFuture<'a, Result<bool>> {
        Absent.reaches_elsewhere(caller, id)
    }

    fn deciders_elsewhere<'a>(&'a self, _: &'a SpaceId, _: bool) -> BoxFuture<'a, Vec<SpaceId>> {
        Box::pin(async { Vec::new() })
    }

    fn deciders_from_elsewhere<'a>(
        &'a self,
        _: &'a SpaceId,
        _: bool,
    ) -> BoxFuture<'a, Vec<SpaceId>> {
        Box::pin(async { Vec::new() })
    }

    fn permissions_elsewhere<'a>(
        &'a self,
        _: &'a SpaceId,
        _: Option<&'a RepositoryId>,
    ) -> BoxFuture<'a, Result<Option<Permissions>>> {
        Box::pin(async { Ok(None) })
    }

    fn space_permissions_elsewhere<'a>(
        &'a self,
        _: &'a SpaceId,
        _: Option<&'a RepositoryId>,
    ) -> BoxFuture<'a, Result<Option<Permissions>>> {
        Box::pin(async { Ok(None) })
    }

    fn reported_above<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<Reported>>> {
        Absent.reported_above(id)
    }

    fn repositories_view(&self) -> BoxFuture<'_, Result<Option<HubView>>> {
        Absent.repositories_view()
    }
}
