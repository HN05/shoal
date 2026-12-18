use std::collections::HashSet;

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::{Absent, callers::Caller};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    files::Attacher,
    model::{RunningAgent, RunningBuild},
};
use shoal_store::tree::OwnAgents;

use super::Recorded;
use crate::daemon::Agents;

pub(super) struct NoAgents;

impl Agents for NoAgents {
    fn attacher<'a>(&'a self, caller: &'a Caller) -> BoxFuture<'a, Attacher> {
        Absent.attacher(caller)
    }

    fn running_agents(&self) -> BoxFuture<'_, Result<Vec<RunningAgent>>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn running_builds(&self) -> BoxFuture<'_, Result<Vec<RunningBuild>>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn stoppable(&self) -> BoxFuture<'_, Result<HashSet<SpaceId>>> {
        Box::pin(async { Ok(HashSet::new()) })
    }

    fn working_agent_spaces(&self) -> BoxFuture<'_, Result<HashSet<SpaceId>>> {
        Box::pin(async { Ok(HashSet::new()) })
    }

    fn own_agents(&self) -> BoxFuture<'_, Result<OwnAgents>> {
        Box::pin(async { Ok(OwnAgents::default()) })
    }

    fn resume_space<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Vec<Vec<String>>>> {
        Absent.resume_space(id)
    }

    fn cancel_restores<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<()>> {
        Absent.cancel_restores(id)
    }

    fn set_launch_aside<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<()>> {
        Absent.set_launch_aside(id)
    }
}

impl Agents for Recorded {
    fn attacher<'a>(&'a self, caller: &'a Caller) -> BoxFuture<'a, Attacher> {
        Absent.attacher(caller)
    }

    fn running_agents(&self) -> BoxFuture<'_, Result<Vec<RunningAgent>>> {
        Absent.running_agents()
    }

    fn running_builds(&self) -> BoxFuture<'_, Result<Vec<RunningBuild>>> {
        Absent.running_builds()
    }

    fn stoppable(&self) -> BoxFuture<'_, Result<HashSet<SpaceId>>> {
        Absent.stoppable()
    }

    fn working_agent_spaces(&self) -> BoxFuture<'_, Result<HashSet<SpaceId>>> {
        Absent.working_agent_spaces()
    }

    fn own_agents(&self) -> BoxFuture<'_, Result<OwnAgents>> {
        Absent.own_agents()
    }

    fn resume_space<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Vec<Vec<String>>>> {
        self.resumed.lock().unwrap().push(id.clone());
        Box::pin(async { Ok(Vec::new()) })
    }

    fn cancel_restores<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<()>> {
        self.cancelled.lock().unwrap().push(id.clone());
        Box::pin(async { Ok(()) })
    }

    fn set_launch_aside<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }
}
