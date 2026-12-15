use std::{
    collections::HashMap,
    sync::{Arc, Mutex, OnceLock, PoisonError},
};

use anyhow::{Context, Result};
use shoal_daemon_base::{claims::ClaimId, operations::Operations};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    links::{OpenOutcome, revert::RevertAction},
    protocol::{Body, operations::OperationKind},
};
use shoal_store::operations::OperationId;

#[derive(Default)]
pub(crate) struct Active(Mutex<HashMap<OperationId, Arc<Live>>>);

impl Active {
    pub(super) fn start(&self, id: OperationId, claim: ClaimId) -> Arc<Live> {
        let live = Arc::new(Live {
            claim,
            opened: OnceLock::new(),
            preparation: Mutex::default(),
        });
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(id, live.clone());
        live
    }

    pub(super) fn finish(&self, id: OperationId) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&id);
    }

    pub(super) fn get(&self, id: OperationId) -> Result<Arc<Live>> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&id)
            .cloned()
            .with_context(|| format!("no worker carries out revert {id}"))
    }
}

pub(super) struct Live {
    pub claim: ClaimId,
    pub opened: OnceLock<OpenOutcome>,
    preparation: Mutex<Option<String>>,
}

impl Live {
    pub fn answered(&self, body: &Body) {
        let preparation = match body {
            Body::WorkspaceStarted(started) => started.operation.clone(),
            Body::OperationStarted(started) => Some(started.id.clone()),
            Body::Opened(outcome) => {
                self.opened.get_or_init(|| outcome.clone());
                return;
            }
            _ => return,
        };
        *self
            .preparation
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = preparation;
    }

    fn preparation(&self, operations: &Operations, workspace: &SpaceId) -> Option<String> {
        let id = self
            .preparation
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()?;
        let entry = operations.get(&id)?;
        (entry.kind == OperationKind::Prepare && entry.workspace == *workspace).then_some(id)
    }

    async fn stop_preparation(&self, operations: &Operations, workspace: &SpaceId) {
        if let Some(id) = self.preparation(operations, workspace)
            && let Some(entry) = operations.get(&id)
            && entry.running()
        {
            entry.interrupt();
            operations.ended(&id).await;
        }
    }

    pub async fn action(&self, operations: &Operations, mut action: RevertAction) -> RevertAction {
        match &mut action {
            RevertAction::Prepare {
                workspace,
                operation,
            } => {
                *operation = self.preparation(operations, workspace);
            }
            RevertAction::Remove { workspace } => {
                self.stop_preparation(operations, workspace).await
            }
            _ => (),
        }
        action
    }
}

#[cfg(test)]
mod tests;
