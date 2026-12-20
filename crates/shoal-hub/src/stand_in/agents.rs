use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::{Absent, callers::Caller};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::files::Attacher;

use super::Recorded;
use crate::daemon::Agents;

pub(super) struct NoAgents;

impl Agents for NoAgents {
    fn attacher<'a>(&'a self, caller: &'a Caller) -> BoxFuture<'a, Attacher> {
        Absent.attacher(caller)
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
