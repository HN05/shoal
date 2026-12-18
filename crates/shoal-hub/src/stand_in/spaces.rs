use std::collections::{HashMap, HashSet};

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::{Absent, callers::Caller};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{hub::directory::UnfinishedBranch, model::Space, priority::Priority};

use crate::daemon::{Receiver, Spaces};

pub(super) struct NoSpaces;

impl Spaces for NoSpaces {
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

    fn receiver_from<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, Result<Receiver>> {
        Box::pin(async { Ok(Receiver::Here(SpaceId::root())) })
    }

    fn with_agents(&self) -> BoxFuture<'_, Result<HashSet<SpaceId>>> {
        Box::pin(async { Ok(HashSet::new()) })
    }

    fn unfinished_branches(&self) -> BoxFuture<'_, Result<HashMap<SpaceId, UnfinishedBranch>>> {
        Box::pin(async { Ok(HashMap::new()) })
    }
}

/// A machine that has `0` alone.
pub(super) struct Finds(pub(super) Space);

impl Spaces for Finds {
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

    fn receiver_from<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Receiver>> {
        Absent.receiver_from(id)
    }

    fn with_agents(&self) -> BoxFuture<'_, Result<HashSet<SpaceId>>> {
        Absent.with_agents()
    }

    fn unfinished_branches(&self) -> BoxFuture<'_, Result<HashMap<SpaceId, UnfinishedBranch>>> {
        Absent.unfinished_branches()
    }
}
