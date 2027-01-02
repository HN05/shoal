use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_daemon_base::callers::reach::Question;
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::config::permissions::Permissions;
use shoal_protocol::hub::directory::HubView;
use shoal_protocol::scope_tokens::ScopeToken;

use crate::daemon::{Hub, Reported};
use crate::scope::Caller;

pub(crate) struct Alone;

impl Hub for Alone {
    fn vouched_caller(&self, token: &ScopeToken) -> Option<Caller> {
        Absent.vouched_caller(token)
    }

    fn runs_elsewhere<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, bool> {
        Box::pin(async { false })
    }

    fn ancestors_elsewhere<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, Result<Vec<SpaceId>>> {
        Box::pin(async { Ok(Vec::new()) })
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
        Absent.reaches_elsewhere(caller, id, question)
    }

    fn deciders_elsewhere<'a>(
        &'a self,
        _: &'a SpaceId,
        _: bool,
    ) -> BoxFuture<'a, Result<Vec<SpaceId>>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn deciders_from_elsewhere<'a>(
        &'a self,
        _: &'a SpaceId,
        _: bool,
    ) -> BoxFuture<'a, Result<Vec<SpaceId>>> {
        Box::pin(async { Ok(Vec::new()) })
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

pub(crate) struct Viewing(pub(crate) HubView);

impl Hub for Viewing {
    fn vouched_caller(&self, token: &ScopeToken) -> Option<Caller> {
        Alone.vouched_caller(token)
    }

    fn runs_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, bool> {
        Alone.runs_elsewhere(id)
    }

    fn ancestors_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Vec<SpaceId>>> {
        Alone.ancestors_elsewhere(id)
    }

    fn reached_through_elsewhere<'a>(&'a self, root: &'a SpaceId) -> BoxFuture<'a, Vec<SpaceId>> {
        Alone.reached_through_elsewhere(root)
    }

    fn reaches_elsewhere<'a>(
        &'a self,
        caller: &'a Caller,
        id: &'a SpaceId,
        question: Question,
    ) -> BoxFuture<'a, Result<bool>> {
        Alone.reaches_elsewhere(caller, id, question)
    }

    fn deciders_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
        up: bool,
    ) -> BoxFuture<'a, Result<Vec<SpaceId>>> {
        Alone.deciders_elsewhere(id, up)
    }

    fn deciders_from_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
        up: bool,
    ) -> BoxFuture<'a, Result<Vec<SpaceId>>> {
        Alone.deciders_from_elsewhere(id, up)
    }

    fn permissions_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
        repository: Option<&'a RepositoryId>,
    ) -> BoxFuture<'a, Result<Option<Permissions>>> {
        Alone.permissions_elsewhere(id, repository)
    }

    fn space_permissions_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
        repository: Option<&'a RepositoryId>,
    ) -> BoxFuture<'a, Result<Option<Permissions>>> {
        Alone.space_permissions_elsewhere(id, repository)
    }

    fn reported_above<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<Reported>>> {
        Alone.reported_above(id)
    }

    fn repositories_view(&self) -> BoxFuture<'_, Result<Option<HubView>>> {
        let view = self.0.clone();
        Box::pin(async move { Ok(Some(view)) })
    }
}

/// A machine whose hub link is down.
pub(crate) struct Unreadable;

impl Hub for Unreadable {
    fn vouched_caller(&self, token: &ScopeToken) -> Option<Caller> {
        Alone.vouched_caller(token)
    }

    fn runs_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, bool> {
        Alone.runs_elsewhere(id)
    }

    fn ancestors_elsewhere<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, Result<Vec<SpaceId>>> {
        Box::pin(async { anyhow::bail!("the hub link is down") })
    }

    fn reached_through_elsewhere<'a>(&'a self, root: &'a SpaceId) -> BoxFuture<'a, Vec<SpaceId>> {
        Alone.reached_through_elsewhere(root)
    }

    fn reaches_elsewhere<'a>(
        &'a self,
        caller: &'a Caller,
        id: &'a SpaceId,
        question: Question,
    ) -> BoxFuture<'a, Result<bool>> {
        Alone.reaches_elsewhere(caller, id, question)
    }

    fn deciders_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
        up: bool,
    ) -> BoxFuture<'a, Result<Vec<SpaceId>>> {
        Alone.deciders_elsewhere(id, up)
    }

    fn deciders_from_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
        up: bool,
    ) -> BoxFuture<'a, Result<Vec<SpaceId>>> {
        Alone.deciders_from_elsewhere(id, up)
    }

    fn permissions_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
        repository: Option<&'a RepositoryId>,
    ) -> BoxFuture<'a, Result<Option<Permissions>>> {
        Alone.permissions_elsewhere(id, repository)
    }

    fn space_permissions_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
        repository: Option<&'a RepositoryId>,
    ) -> BoxFuture<'a, Result<Option<Permissions>>> {
        Alone.space_permissions_elsewhere(id, repository)
    }

    fn reported_above<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<Reported>>> {
        Alone.reported_above(id)
    }

    fn repositories_view(&self) -> BoxFuture<'_, Result<Option<HubView>>> {
        Box::pin(async { anyhow::bail!("the hub link is down") })
    }
}

pub(crate) struct Far {
    pub(crate) far: SpaceId,
    pub(crate) permissions: Permissions,
}

impl Hub for Far {
    fn vouched_caller(&self, token: &ScopeToken) -> Option<Caller> {
        Alone.vouched_caller(token)
    }

    fn runs_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, bool> {
        Box::pin(async move { *id == self.far })
    }

    fn ancestors_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Vec<SpaceId>>> {
        Alone.ancestors_elsewhere(id)
    }

    fn reached_through_elsewhere<'a>(&'a self, root: &'a SpaceId) -> BoxFuture<'a, Vec<SpaceId>> {
        Alone.reached_through_elsewhere(root)
    }

    fn reaches_elsewhere<'a>(
        &'a self,
        caller: &'a Caller,
        id: &'a SpaceId,
        question: Question,
    ) -> BoxFuture<'a, Result<bool>> {
        Alone.reaches_elsewhere(caller, id, question)
    }

    fn deciders_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
        online: bool,
    ) -> BoxFuture<'a, Result<Vec<SpaceId>>> {
        Alone.deciders_elsewhere(id, online)
    }

    fn deciders_from_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
        _: bool,
    ) -> BoxFuture<'a, Result<Vec<SpaceId>>> {
        let deciders = (*id == self.far).then(|| id.clone());
        Box::pin(async move { Ok(deciders.into_iter().collect()) })
    }

    fn permissions_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
        repository: Option<&'a RepositoryId>,
    ) -> BoxFuture<'a, Result<Option<Permissions>>> {
        Alone.permissions_elsewhere(id, repository)
    }

    fn space_permissions_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
        _: Option<&'a RepositoryId>,
    ) -> BoxFuture<'a, Result<Option<Permissions>>> {
        let reported = (*id == self.far).then_some(self.permissions);
        Box::pin(async move { Ok(reported) })
    }

    fn reported_above<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<Reported>>> {
        Alone.reported_above(id)
    }

    fn repositories_view(&self) -> BoxFuture<'_, Result<Option<HubView>>> {
        Alone.repositories_view()
    }
}

/// A hub that lists `far`, with an agent on another machine, above
/// `below`, and no other space elsewhere.
pub(crate) struct Above {
    pub(crate) far: SpaceId,
    pub(crate) below: SpaceId,
}

impl Hub for Above {
    fn vouched_caller(&self, token: &ScopeToken) -> Option<Caller> {
        Alone.vouched_caller(token)
    }

    fn runs_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, bool> {
        Box::pin(async move { *id == self.far })
    }

    fn ancestors_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Vec<SpaceId>>> {
        Alone.ancestors_elsewhere(id)
    }

    fn reached_through_elsewhere<'a>(&'a self, root: &'a SpaceId) -> BoxFuture<'a, Vec<SpaceId>> {
        Alone.reached_through_elsewhere(root)
    }

    fn reaches_elsewhere<'a>(
        &'a self,
        caller: &'a Caller,
        id: &'a SpaceId,
        question: Question,
    ) -> BoxFuture<'a, Result<bool>> {
        Alone.reaches_elsewhere(caller, id, question)
    }

    fn deciders_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
        _: bool,
    ) -> BoxFuture<'a, Result<Vec<SpaceId>>> {
        let deciders = (*id == self.below).then(|| self.far.clone());
        Box::pin(async move { Ok(deciders.into_iter().collect()) })
    }

    fn deciders_from_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
        up: bool,
    ) -> BoxFuture<'a, Result<Vec<SpaceId>>> {
        Alone.deciders_from_elsewhere(id, up)
    }

    fn permissions_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
        repository: Option<&'a RepositoryId>,
    ) -> BoxFuture<'a, Result<Option<Permissions>>> {
        Alone.permissions_elsewhere(id, repository)
    }

    fn space_permissions_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
        repository: Option<&'a RepositoryId>,
    ) -> BoxFuture<'a, Result<Option<Permissions>>> {
        Alone.space_permissions_elsewhere(id, repository)
    }

    fn reported_above<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<Reported>>> {
        Alone.reported_above(id)
    }

    fn repositories_view(&self) -> BoxFuture<'_, Result<Option<HubView>>> {
        Alone.repositories_view()
    }
}

/// [`Above`] behind a link that fails every lookup of the spaces above
/// until `open` is set, as before the hub link opens after a start.
pub(crate) struct Opening {
    pub(crate) open: std::sync::Arc<std::sync::atomic::AtomicBool>,
    pub(crate) above: Above,
}

impl Opening {
    fn reached(&self) -> Result<()> {
        let open = self.open.load(std::sync::atomic::Ordering::SeqCst);
        anyhow::ensure!(open, "no link to the hub");
        Ok(())
    }
}

impl Hub for Opening {
    fn vouched_caller(&self, token: &ScopeToken) -> Option<Caller> {
        self.above.vouched_caller(token)
    }

    fn runs_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, bool> {
        self.above.runs_elsewhere(id)
    }

    fn ancestors_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Vec<SpaceId>>> {
        self.above.ancestors_elsewhere(id)
    }

    fn reached_through_elsewhere<'a>(&'a self, root: &'a SpaceId) -> BoxFuture<'a, Vec<SpaceId>> {
        self.above.reached_through_elsewhere(root)
    }

    fn reaches_elsewhere<'a>(
        &'a self,
        caller: &'a Caller,
        id: &'a SpaceId,
        question: Question,
    ) -> BoxFuture<'a, Result<bool>> {
        self.above.reaches_elsewhere(caller, id, question)
    }

    fn deciders_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
        up: bool,
    ) -> BoxFuture<'a, Result<Vec<SpaceId>>> {
        Box::pin(async move {
            self.reached()?;
            self.above.deciders_elsewhere(id, up).await
        })
    }

    fn deciders_from_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
        up: bool,
    ) -> BoxFuture<'a, Result<Vec<SpaceId>>> {
        Box::pin(async move {
            self.reached()?;
            self.above.deciders_from_elsewhere(id, up).await
        })
    }

    fn permissions_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
        repository: Option<&'a RepositoryId>,
    ) -> BoxFuture<'a, Result<Option<Permissions>>> {
        self.above.permissions_elsewhere(id, repository)
    }

    fn space_permissions_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
        repository: Option<&'a RepositoryId>,
    ) -> BoxFuture<'a, Result<Option<Permissions>>> {
        self.above.space_permissions_elsewhere(id, repository)
    }

    fn reported_above<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<Reported>>> {
        self.above.reported_above(id)
    }

    fn repositories_view(&self) -> BoxFuture<'_, Result<Option<HubView>>> {
        self.above.repositories_view()
    }
}
