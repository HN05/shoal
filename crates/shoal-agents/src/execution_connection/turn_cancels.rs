//! The cancels of agents' turns that the daemon asks of the wrappers that
//! serve those agents as ACP clients, through each wrapper's connection.
use std::{
    collections::HashMap,
    sync::{Mutex, PoisonError},
};

use shoal_ids::execution_ids::ExecutionId;
use tokio::sync::{mpsc, watch};

use super::Controls;
use crate::protocol::Control;

/// The connected executions a cancel reaches.
#[derive(Default)]
pub struct TurnCancels(Mutex<HashMap<ExecutionId, mpsc::UnboundedSender<()>>>);

impl TurnCancels {
    /// Ask the wrapper of `execution` to cancel its agent's turn; whether
    /// the execution is connected to hear it.
    pub fn cancel(&self, execution: &ExecutionId) -> bool {
        let connected = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        (connected.get(execution)).is_some_and(|cancels| cancels.send(()).is_ok())
    }

    /// Send the cancels asked of `execution` through `controls` until its
    /// connection `ended`.
    pub(super) async fn forward(
        &self,
        execution: &ExecutionId,
        controls: &Controls,
        mut ended: watch::Receiver<bool>,
    ) {
        let (sender, mut cancels) = mpsc::unbounded_channel();
        self.connected(execution, sender.clone());
        loop {
            tokio::select! {
                biased;
                () = connection_ends(&mut ended) => break,
                Some(()) = cancels.recv() => {
                    if controls.send(&Control::CancelTurn).await.is_err() {
                        break;
                    }
                }
            }
        }
        self.disconnected(execution, &sender);
    }

    fn connected(&self, execution: &ExecutionId, cancels: mpsc::UnboundedSender<()>) {
        let mut connected = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        connected.insert(execution.clone(), cancels);
    }

    /// Forget `execution`'s `cancels`, unless a later connection of it
    /// replaced them.
    fn disconnected(&self, execution: &ExecutionId, cancels: &mpsc::UnboundedSender<()>) {
        let mut connected = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if connected
            .get(execution)
            .is_some_and(|current| current.same_channel(cancels))
        {
            connected.remove(execution);
        }
    }
}

/// Once `ended` says the connection ended, or its sender is gone.
async fn connection_ends(ended: &mut watch::Receiver<bool>) {
    let _ = ended.wait_for(|ended| *ended).await;
}

#[cfg(test)]
mod tests;
