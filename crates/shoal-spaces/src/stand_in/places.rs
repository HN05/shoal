use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::{Absent, callers::Caller};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::sessions::Origin;
use shoal_protocol::space_names::SpaceName;

use crate::daemon::Places;
use crate::stand_in::Recorded;

impl Places for Recorded {
    fn close_space_places<'a>(&'a self, id: &'a SpaceId, _: &'a SpaceName) -> BoxFuture<'a, ()> {
        self.closed_places.lock().unwrap().push(id.clone());
        Box::pin(async {})
    }

    fn relabel_space_session<'a>(
        &'a self,
        id: &'a SpaceId,
        name: &'a SpaceName,
    ) -> BoxFuture<'a, ()> {
        let relabelled = (id.clone(), name.clone());
        self.relabelled_sessions.lock().unwrap().push(relabelled);
        Box::pin(async {})
    }

    fn relabel_space_places<'a>(
        &'a self,
        id: &'a SpaceId,
        previous: &'a SpaceName,
        _: &'a Caller,
    ) -> BoxFuture<'a, ()> {
        let relabelled = (id.clone(), previous.clone());
        self.relabelled_places.lock().unwrap().push(relabelled);
        Box::pin(async {})
    }

    fn owned_places(
        &self,
        space: Option<SpaceId>,
    ) -> BoxFuture<'_, Result<Vec<(SpaceId, Origin)>>> {
        Places::owned_places(&Absent, space)
    }

    fn take_chat_place<'a>(
        &'a self,
        chat: &'a SpaceId,
        place: Origin,
    ) -> BoxFuture<'a, Result<()>> {
        Places::take_chat_place(&Absent, chat, place)
    }
}

pub(crate) struct Unopened(pub(crate) Recorded);

impl Places for Unopened {
    fn close_space_places<'a>(&'a self, id: &'a SpaceId, name: &'a SpaceName) -> BoxFuture<'a, ()> {
        Places::close_space_places(&self.0, id, name)
    }

    fn relabel_space_session<'a>(
        &'a self,
        id: &'a SpaceId,
        name: &'a SpaceName,
    ) -> BoxFuture<'a, ()> {
        Places::relabel_space_session(&self.0, id, name)
    }

    fn relabel_space_places<'a>(
        &'a self,
        id: &'a SpaceId,
        previous: &'a SpaceName,
        caller: &'a Caller,
    ) -> BoxFuture<'a, ()> {
        Places::relabel_space_places(&self.0, id, previous, caller)
    }

    fn owned_places(&self, _: Option<SpaceId>) -> BoxFuture<'_, Result<Vec<(SpaceId, Origin)>>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn take_chat_place<'a>(
        &'a self,
        chat: &'a SpaceId,
        place: Origin,
    ) -> BoxFuture<'a, Result<()>> {
        Places::take_chat_place(&Absent, chat, place)
    }
}
