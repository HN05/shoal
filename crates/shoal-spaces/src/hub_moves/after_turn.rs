//! Moves to a joined machine that would stop the agent that asks for them,
//! as one of its own space does: Shoal records the move and starts it once
//! that agent's turn ends. See `docs/design/moves.md`.
use crate::Spaces;
use crate::daemon::Daemon;
use crate::model::RunningAgent;
use anyhow::Result;
use rusqlite::Connection;
use rusqlite::{OptionalExtension as _, params};
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;
use shoal_store::records::Json;

use crate::{
    protocol::operations::{Ended, Failure, OperationSpec, Outcome},
    time::UnixTime,
    transfer::{DeferredMove, MoveOrder},
    {alerts::AlertKind, log, scope::Caller},
};

mod order;

use order::OrderRecord;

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
        for id in &order.spaces {
            let carried = self.carried_by(daemon, id, &carrying).await?;
            let mut ended = std::iter::once(id).chain(carried.iter().map(|space| &space.id));
            if ended.any(|ended| *ended == caller.space_id) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Replaces a move it recorded before.
    pub async fn move_after_turn(&self, caller: &Caller, order: MoveOrder) -> Result<DeferredMove> {
        let (space, order) = (
            caller.space_id.clone(),
            Json::<OrderRecord>::new(order.into()),
        );
        let recorded = space.clone();
        (self.store)
            .write(move |tx| {
                tx.execute(
                    "INSERT INTO pending_moves(space_id,move_order,created_at) VALUES (?1,?2,?3)
                        ON CONFLICT(space_id) DO UPDATE SET move_order=excluded.move_order,
                            operation_id=NULL,created_at=excluded.created_at",
                    params![recorded, order, UnixTime::now()],
                )?;
                Ok(())
            })
            .await?;
        Ok(DeferredMove { space })
    }

    /// Acts with the scope of that agent's space.
    pub async fn start_moves_after_turns(&self, daemon: &dyn Daemon) -> Result<()> {
        for (space, order) in self.store.read(waiting_moves).await? {
            if !daemon
                .executions()
                .turn_ended(&space, &|agent: &RunningAgent| agent.space_id == space)
                .await?
            {
                continue;
            }
            let caller = Caller::of_space(space.clone());
            let first = order.spaces[0].clone();
            let spec = OperationSpec::Move {
                order: Box::new(order),
            };
            match self
                .operations
                .spawn(first, spec, None, Some(&caller))
                .await
            {
                Ok(id) => {
                    // The move runs: a record left waiting would start it
                    // again.
                    if let Err(error) = self.record_started(daemon, &space, &id).await {
                        log!("the move of space {space} after its turn is untracked: {error:#}");
                        self.forget_move_after_turn(&space).await;
                    }
                }
                Err(error) => {
                    self.forget_move_after_turn(&space).await;
                    let text = format!("The move of your space did not start: {error:#}");
                    self.tell_mover(daemon, &space, text).await;
                }
            }
        }
        Ok(())
    }

    /// Tells the agent how it went when it ended before this could.
    async fn record_started(&self, daemon: &dyn Daemon, space: &SpaceId, id: &str) -> Result<()> {
        let (recorded, operation) = (space.clone(), id.to_owned());
        (self.store)
            .write(move |tx| started(tx, &recorded, &operation))
            .await?;
        let ending = self.operations.ending_of(id).flatten();
        if let Some(ended) = ending {
            self.tell_move_after_turn(daemon, id, &ended).await;
        }
        Ok(())
    }

    /// Runs once the operation `ended` with the space still here.
    pub async fn tell_move_after_turn(&self, daemon: &dyn Daemon, id: &str, ended: &Ended) {
        // Taken in one write, so only one of those who read the end tells.
        let operation = id.to_owned();
        let space = (self.store).write(move |tx| take_move_of_operation(tx, &operation));
        let space = match space.await {
            Ok(Some(space)) => space,
            Ok(None) => return,
            Err(error) => {
                log!("the move of operation {id} is untold: {error:#}");
                return;
            }
        };
        self.tell_mover(daemon, &space, stayed_message(&space, ended))
            .await;
    }

    /// One that ended without telling, as when its worker went without
    /// reporting, tells its agent how it ended. One this daemon does not
    /// know, as one a restart cut off, which Shoal finishes as it finishes
    /// any interrupted move, tells its agent so.
    pub async fn forget_moves_cut_off(&self, daemon: &dyn Daemon) -> Result<()> {
        for (space, operation) in self.store.read(started_moves).await? {
            if let Some(ending) = self.operations.ending_of(&operation) {
                if let Some(ended) = ending {
                    self.tell_move_after_turn(daemon, &operation, &ended).await;
                }
                continue;
            }
            self.forget_move_after_turn(&space).await;
            let text = "Shoal restarted during the move of your space, which it finishes on its own; shoal status shows where your space is now";
            self.tell_mover(daemon, &space, text.to_owned()).await;
        }
        Ok(())
    }

    async fn forget_move_after_turn(&self, space: &SpaceId) {
        let forgotten = space.clone();
        let forgetting = (self.store).write(move |tx| {
            tx.execute("DELETE FROM pending_moves WHERE space_id=?1", [&forgotten])?;
            Ok(())
        });
        if let Err(error) = forgetting.await {
            log!("forget the move of space {space} after its turn: {error:#}");
        }
    }

    async fn tell_mover(&self, daemon: &dyn Daemon, space: &SpaceId, text: String) {
        let told = daemon
            .messages()
            .queue_agent_message(space, AlertKind::MoveFinished, text);
        if let Err(error) = told.await {
            log!("the move of space {space} is untold: {error:#}");
        }
    }
}

/// By the space of each agent.
pub fn waiting_moves(db: &Connection) -> Result<Vec<(SpaceId, MoveOrder)>> {
    let mut statement =
        db.prepare("SELECT space_id,move_order FROM pending_moves WHERE operation_id IS NULL")?;
    let rows = statement.query_map([], |row| {
        let order: Json<OrderRecord> = row.get(1)?;
        Ok((row.get(0)?, order.into_inner().into()))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Returns the space of its agent.
fn take_move_of_operation(tx: &Write<'_>, id: &str) -> Result<Option<SpaceId>> {
    Ok(tx
        .query_row(
            "DELETE FROM pending_moves WHERE operation_id=?1 RETURNING space_id",
            [id],
            |row| row.get(0),
        )
        .optional()?)
}

/// By the space of each agent, with the operation that runs each.
pub fn started_moves(db: &Connection) -> Result<Vec<(SpaceId, String)>> {
    let mut statement = db.prepare(
        "SELECT space_id,operation_id FROM pending_moves WHERE operation_id IS NOT NULL",
    )?;
    let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn started(tx: &Write<'_>, space: &SpaceId, id: &str) -> Result<()> {
    tx.execute(
        "UPDATE pending_moves SET operation_id=?2 WHERE space_id=?1",
        params![space, id],
    )?;
    Ok(())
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
