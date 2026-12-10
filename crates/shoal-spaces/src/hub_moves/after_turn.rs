//! Moves to a joined machine that would stop the agent that asks for them,
//! as one of its own space does: Shoal records the move as waiting and
//! starts it once that agent's turn ends. See `docs/design/moves.md`.
use crate::Spaces;
use crate::daemon::Daemon;
use crate::model::RunningAgent;
use anyhow::Result;
use shoal_ids::space_ids::SpaceId;

use crate::spaces::export::records;
use crate::{
    protocol::operations::{Ended, Failure, OperationSpec, Outcome},
    transfer::{DeferredMove, MoveOrder},
    {alerts::AlertKind, log, scope::Caller},
};

impl Spaces {
    /// The caller's space is among them, or goes with one of them. A copy
    /// stops nothing.
    pub async fn move_stops_caller(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        order: &MoveOrder,
    ) -> Result<bool> {
        if order.keep {
            return Ok(false);
        }
        let carrying = order.carrying();
        let moved = self.moved_spaces(daemon, &order.spaces, &carrying).await?;
        Ok(moved.contains(&caller.space_id))
    }

    /// Replaces a move it recorded before that has not started.
    pub async fn move_after_turn(&self, caller: &Caller, order: MoveOrder) -> Result<DeferredMove> {
        let space = caller.space_id.clone();
        let mover = space.clone();
        (self.store)
            .write(move |tx| records::wait(tx, &mover, order))
            .await?;
        Ok(DeferredMove { space })
    }

    /// Acts with the scope of that agent's space.
    pub async fn start_moves_after_turns(&self, daemon: &dyn Daemon) -> Result<()> {
        for (space, waiting) in records::all_waiting(&self.store.state()) {
            if waiting.worker.is_some()
                || !daemon
                    .executions()
                    .turn_ended(&space, &|agent: &RunningAgent| agent.space_id == space)
                    .await?
            {
                continue;
            }
            let caller = Caller::of_space(space.clone());
            match self
                .start_move_after_turn(daemon, waiting.order, &caller)
                .await
            {
                // Another step holds one of its spaces, so it waits for the
                // next turn's end.
                Ok(None) => {}
                Ok(Some(id)) => {
                    // The move runs: one left unstarted would start again.
                    if let Err(error) = self.record_started(daemon, &space, &id).await {
                        log!("the move of space {space} after its turn is untracked: {error:#}");
                    }
                }
                Err(error) => {
                    self.forget_move_after_turn(&space, None).await;
                    let text = format!("The move of your space did not start: {error:#}");
                    self.tell_mover(daemon, &space, text).await;
                }
            }
        }
        Ok(())
    }

    /// Starts the worker of `order` as [`Self::spawn_claiming`] does. It
    /// checks the queue's waits again, since an agent may have queued one
    /// on a moving space while the move waited.
    async fn start_move_after_turn(
        &self,
        daemon: &dyn Daemon,
        order: MoveOrder,
        caller: &Caller,
    ) -> Result<Option<String>> {
        self.ensure_waits_stay(daemon, &order).await?;
        let spaces = order.spaces.clone();
        let spec = OperationSpec::Move {
            order: Box::new(order),
        };
        self.spawn_claiming(&spaces, spec, None, caller).await
    }

    /// Tells the agent how it went when the worker `id` ended before this
    /// could.
    async fn record_started(&self, daemon: &dyn Daemon, space: &SpaceId, id: &str) -> Result<()> {
        let (mover, worker) = (space.clone(), id.to_owned());
        (self.store)
            .write(move |tx| records::started(tx, &mover, Some(&worker)))
            .await?;
        let ending = self.operations.ending_of(id).flatten();
        if let Some(ended) = ending {
            self.tell_move_after_turn(daemon, id, &ended).await;
        }
        Ok(())
    }

    /// Runs once the worker `id` ended. A move that still waits for it
    /// never took its space, which stayed here, so its agent hears how the
    /// worker ended. One the worker took tells its agent when it ends with
    /// the space here.
    pub async fn tell_move_after_turn(&self, daemon: &dyn Daemon, id: &str, ended: &Ended) {
        let waiting = records::all_waiting(&self.store.state());
        let mut movers = waiting.into_iter();
        let Some((space, _)) = movers.find(|(_, waiting)| waiting.worker.as_deref() == Some(id))
        else {
            return;
        };
        // Taken in one write, so only one of those who read the end tells.
        if self.forget_move_after_turn(&space, Some(id)).await {
            self.tell_mover(daemon, &space, stayed_message(&space, ended))
                .await;
        }
    }

    /// One whose worker ended without telling, as when it went without
    /// reporting, tells its agent how it ended. One whose worker this
    /// daemon does not know, as one a restart cut off before the worker took
    /// its space, waits to start again.
    pub async fn restart_moves_cut_off(&self, daemon: &dyn Daemon) -> Result<()> {
        for (space, waiting) in records::all_waiting(&self.store.state()) {
            let Some(worker) = waiting.worker else {
                continue;
            };
            match self.operations.ending_of(&worker) {
                Some(Some(ended)) => self.tell_move_after_turn(daemon, &worker, &ended).await,
                Some(None) => {}
                None => {
                    let mover = space.clone();
                    (self.store)
                        .write(move |tx| records::started(tx, &mover, None))
                        .await?;
                }
            }
        }
        Ok(())
    }

    /// Returns whether it forgot it: a move of the space that waits for
    /// `worker`, or with none, one that never started.
    async fn forget_move_after_turn(&self, space: &SpaceId, worker: Option<&str>) -> bool {
        let (mover, worker) = (space.clone(), worker.map(str::to_owned));
        let forgetting =
            (self.store).write(move |tx| records::forget_untaken(tx, &mover, worker.as_deref()));
        match forgetting.await {
            Ok(forgotten) => forgotten,
            Err(error) => {
                log!("forget the move of space {space} after its turn: {error:#}");
                false
            }
        }
    }

    pub(crate) async fn tell_mover(&self, daemon: &dyn Daemon, space: &SpaceId, text: String) {
        let told = daemon
            .messages()
            .queue_agent_message(space, AlertKind::MoveFinished, text);
        if let Err(error) = told.await {
            log!("the move of space {space} is untold: {error:#}");
        }
    }
}

pub fn stayed_message(space: &SpaceId, ended: &Ended) -> String {
    match ended {
        Ended::Succeeded(outcome) => match outcome.as_ref() {
            Outcome::Moved(report) => {
                // A space the move carried with one it took fails with that
                // one, which the report lists in its place.
                let own = report.failed.iter().find(|failed| failed.id == *space);
                match own.or(report.failed.first()) {
                    Some(failed) => format!("Your space did not move: {}", failed.error),
                    None => "Your space stayed on this machine while the spaces it moved went"
                        .to_owned(),
                }
            }
            _ => "Your space did not move".to_owned(),
        },
        Ended::Failed(Failure::Unconfirmed { question }) => format!(
            "Your space did not move: the move asks \"{question}\"; run it again with --yes to agree"
        ),
        Ended::Failed(failure) => format!(
            "Your space did not move: {}",
            failure.message().unwrap_or("its worker failed")
        ),
    }
}

#[cfg(test)]
mod tests;
