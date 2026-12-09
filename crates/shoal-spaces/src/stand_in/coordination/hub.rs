//! Coordination's hub, for the tests whose spaces are all on this machine.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_daemon_base::callers::reach::Question;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::config::permissions::Permissions;
use shoal_protocol::hub::directory::HubView;
use shoal_protocol::scope_tokens::ScopeToken;

use crate::scope::Caller;

/// A machine in no hub: no other machine runs a space, or reports one
/// above this machine's, a decider there or their permissions.
pub(crate) struct Alone;

impl shoal_coordination::daemon::Hub for Alone {
    fn vouched_caller(&self, token: &ScopeToken) -> Option<Caller> {
        shoal_coordination::daemon::Hub::vouched_caller(&Absent, token)
    }

    fn runs_elsewhere<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, bool> {
        Box::pin(async { false })
    }

    fn ancestors_elsewhere<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, Vec<SpaceId>> {
        Box::pin(async { Default::default() })
    }

    fn reached_through_elsewhere<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, Vec<SpaceId>> {
        Box::pin(async { Vec::new() })
    }

    fn reaches_elsewhere<'a>(
        &'a self,
        caller: &'a Caller,
        id: &'a SpaceId,
        question: Question,
    ) -> BoxFuture<'a, Result<bool>> {
        shoal_coordination::daemon::Hub::reaches_elsewhere(&Absent, caller, id, question)
    }

    fn deciders_elsewhere<'a>(&'a self, _: &'a SpaceId, _: bool) -> BoxFuture<'a, Vec<SpaceId>> {
        Box::pin(async { Default::default() })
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
        Box::pin(async { Ok(Default::default()) })
    }

    fn space_permissions_elsewhere<'a>(
        &'a self,
        _: &'a SpaceId,
        _: Option<&'a RepositoryId>,
    ) -> BoxFuture<'a, Result<Option<Permissions>>> {
        Box::pin(async { Ok(None) })
    }

    fn reported_above<'a>(
        &'a self,
        id: &'a SpaceId,
    ) -> BoxFuture<'a, Result<Option<shoal_coordination::daemon::Reported>>> {
        shoal_coordination::daemon::Hub::reported_above(&Absent, id)
    }

    fn repositories_view(&self) -> BoxFuture<'_, Result<Option<HubView>>> {
        shoal_coordination::daemon::Hub::repositories_view(&Absent)
    }
}
