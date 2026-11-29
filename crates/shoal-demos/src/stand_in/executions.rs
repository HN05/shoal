//! The executions the fixture recorded in its store.
use std::collections::BTreeMap;

use anyhow::{Context as _, Result};
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::scope_tokens::ScopeToken;

use super::Recorded;
use crate::{
    daemon::{Executions, Joining},
    model::Execution,
};

impl Executions for Recorded {
    fn launch_ended_unrun(&self, launch: &str) -> bool {
        Absent.launch_ended_unrun(launch)
    }

    fn completing(&self, execution: &ExecutionId) -> bool {
        self.0.completing.lock().unwrap().contains(execution)
    }

    fn execution<'a>(&'a self, id: &'a ExecutionId) -> BoxFuture<'a, Result<Option<Execution>>> {
        let id = id.to_owned();
        Box::pin((self.0.store).read(move |db| shoal_store::find_execution(db, &id)))
    }

    fn scope_token<'a>(&'a self, id: &'a ExecutionId) -> BoxFuture<'a, Result<ScopeToken>> {
        let id = id.to_owned();
        Box::pin((self.0.store).read(move |db| {
            shoal_store::scope_token(db, &id)?.context("the execution has no scope token")
        }))
    }

    fn joining<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Joining>> {
        let joining = self.workspace(id).map(|workspace| Joining {
            space: (&workspace).into(),
            configured: BTreeMap::new(),
            ports: Vec::new(),
        });
        Box::pin(async { joining })
    }
}
