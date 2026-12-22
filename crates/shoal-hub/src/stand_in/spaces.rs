use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::{Absent, callers::Caller};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{model::Space, priority::Priority};

use crate::daemon::{Receiver, Spaces};

pub(super) struct NoSpaces;

impl Spaces for NoSpaces {
    fn apply_change(
        &self,
        order: u64,
        opener: shoal_ids::space_ids::SpaceId,
        change: shoal_protocol::hub::notices::ThreadChange,
    ) -> BoxFuture<'_, Result<()>> {
        shoal_daemon_base::Absent.apply_change(order, opener, change)
    }

    fn space<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Space>> {
        Absent.space(id)
    }

    fn find_space<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, Result<Option<Space>>> {
        Box::pin(async { Ok(None) })
    }

    fn listed_spaces<'a>(&'a self, _: &'a Caller) -> BoxFuture<'a, Result<Vec<Space>>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn spaces_within<'a>(&'a self, root: Option<&'a SpaceId>) -> BoxFuture<'a, Result<Vec<Space>>> {
        Absent.spaces_within(root)
    }

    fn priority<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Priority>> {
        Absent.priority(id)
    }

    fn priority_set_on<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<Priority>>> {
        Absent.priority_set_on(id)
    }

    fn user_holds<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<bool>> {
        Absent.user_holds(id)
    }

    fn receiver_from<'a>(&'a self, _: &'a SpaceId, _: bool) -> BoxFuture<'a, Result<Receiver>> {
        Box::pin(async { Ok(Receiver::Here(SpaceId::root())) })
    }
}

/// A machine that has `0` and the space it holds, which takes events
/// addressed to it.
pub(super) struct Finds(pub(super) Space);

impl Spaces for Finds {
    fn apply_change(
        &self,
        order: u64,
        opener: shoal_ids::space_ids::SpaceId,
        change: shoal_protocol::hub::notices::ThreadChange,
    ) -> BoxFuture<'_, Result<()>> {
        shoal_daemon_base::Absent.apply_change(order, opener, change)
    }

    fn space<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Space>> {
        Absent.space(id)
    }

    fn find_space<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<Space>>> {
        let found = (&self.0.id == id).then(|| self.0.clone());
        Box::pin(async move { Ok(found) })
    }

    fn listed_spaces<'a>(&'a self, caller: &'a Caller) -> BoxFuture<'a, Result<Vec<Space>>> {
        Absent.listed_spaces(caller)
    }

    fn spaces_within<'a>(&'a self, root: Option<&'a SpaceId>) -> BoxFuture<'a, Result<Vec<Space>>> {
        Absent.spaces_within(root)
    }

    fn priority<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Priority>> {
        Absent.priority(id)
    }

    fn priority_set_on<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<Priority>>> {
        Absent.priority_set_on(id)
    }

    fn user_holds<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<bool>> {
        Absent.user_holds(id)
    }

    fn receiver_from<'a>(
        &'a self,
        id: &'a SpaceId,
        past_acting: bool,
    ) -> BoxFuture<'a, Result<Receiver>> {
        if id != &self.0.id {
            return Absent.receiver_from(id, past_acting);
        }
        Box::pin(async move { Ok(Receiver::Here(id.clone())) })
    }
}
