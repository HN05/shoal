//! The executions the fixture recorded in its store.
use std::collections::BTreeMap;

use anyhow::{Context as _, Result};
use futures_util::future::BoxFuture;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::scope_tokens::ScopeToken;

use super::Recorded;
use crate::{
    daemon::{Executions, Joining},
    model::Execution,
};
use shoal_protocol::state::ExecutionState;

impl Executions for Recorded {
    fn execution<'a>(&'a self, id: &'a ExecutionId) -> BoxFuture<'a, Result<Option<Execution>>> {
        let verifying = self.0.verifying.lock().unwrap().contains(id);
        let id = id.to_owned();
        Box::pin(async move {
            let mut execution = (self.0.store)
                .read(move |db| shoal_store::find_execution(db.state(), &id))
                .await?;
            if let Some(execution) = execution.as_mut().filter(|_| verifying) {
                execution.state = ExecutionState::Verifying;
            }
            Ok(execution)
        })
    }

    fn scope_token<'a>(&'a self, id: &'a ExecutionId) -> BoxFuture<'a, Result<ScopeToken>> {
        let token = (self.0.scope_tokens.lock().unwrap()).get(id).cloned();
        Box::pin(async { token.context("the execution has no scope token") })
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
