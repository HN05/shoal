use super::{Entry, Operations, worker};
use crate::callers::{Caller, Requester};
use crate::protocol::operations::{Ended, Failure, OperationKind, OperationSpec, Order};
use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use std::{collections::BTreeMap, sync::Arc};

pub(super) struct Reserved<'a> {
    operations: &'a Arc<Operations>,
    caller: &'a Caller,
    id: String,
    entry: Arc<Entry>,
    started: bool,
}

impl Operations {
    pub(super) fn reserve<'a>(
        self: &'a Arc<Self>,
        workspace: SpaceId,
        kind: OperationKind,
        caller: &'a Caller,
    ) -> Reserved<'a> {
        let starter = caller.space_id.clone().unless_root();
        let (id, entry) = self.register(workspace, kind, starter);
        Reserved {
            operations: self,
            caller,
            id,
            entry,
            started: false,
        }
    }
}

impl Reserved<'_> {
    pub(super) fn id(&self) -> &str {
        &self.id
    }

    pub(super) async fn start(
        mut self,
        spec: OperationSpec,
        env: Option<BTreeMap<String, String>>,
    ) -> Result<String> {
        assert_eq!(self.entry.kind, spec.kind());
        let operations = self.operations.clone();
        // An update waits for the worker, which cannot report to the replacement.
        let operation = operations.gates.owned_operation().await;
        let order = Order {
            id: self.id.clone(),
            spec,
        };
        let token = self
            .caller
            .carries_token()
            .then(|| operations.issue(self.caller));
        let mut worker = operations
            .start_worker(&order, env, token.as_ref())
            .inspect_err(|_| {
                if let Some(token) = &token {
                    operations.revoke(token);
                }
            })?;
        self.started = true;
        let entry = self.entry.clone();
        entry.update(|state| state.interrupt = worker.interrupt.take());
        let ended = self.id.clone();
        tokio::spawn(async move {
            let released = async {
                if let Some(token) = token {
                    operations.revoke(&token);
                }
            };
            worker::supervise(entry, worker, operation, released).await;
            operations.expire(&ended).await;
        });
        Ok(order.id)
    }
}

impl Drop for Reserved<'_> {
    fn drop(&mut self) {
        if !self.started {
            self.entry.update(|state| {
                state.ended = Some(Ended::Failed(Failure::Failed {
                    message: "the operation's worker did not start".into(),
                }));
            });
            self.operations.forget(&self.id);
        }
    }
}
