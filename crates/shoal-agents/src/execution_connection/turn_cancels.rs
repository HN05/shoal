use std::{
    collections::HashMap,
    sync::{Mutex, PoisonError},
};

use shoal_ids::execution_ids::ExecutionId;
use tokio::sync::{mpsc, watch};

use super::Controls;
use crate::protocol::Control;

#[derive(Default)]
pub struct TurnCancels(Mutex<HashMap<ExecutionId, mpsc::UnboundedSender<()>>>);

impl TurnCancels {
    pub fn cancel(&self, execution: &ExecutionId) -> bool {
        let connected = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        (connected.get(execution)).is_some_and(|cancels| cancels.send(()).is_ok())
    }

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

    /// A later connection of the execution may have replaced them.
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

async fn connection_ends(ended: &mut watch::Receiver<bool>) {
    let _ = ended.wait_for(|ended| *ended).await;
}

#[cfg(test)]
mod tests;
