//! The user pausing this machine until they unpause it. `docs/design/hub.md`
//! says what a pause stops and hands over.
use shoal_store::Write;
use shoal_store::records::Json;
use std::time::Duration;

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension as _, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_daemon_base::claims::{Claim, ClaimKind, Wanted, records};
use shoal_protocol::time::UnixTime;

use crate::{
    Agents,
    daemon::Daemon,
    refusal::{Reason, Refusal},
    shutdown_stop::{HandoverWindow, Shutdown},
};

/// The longest a pause's hand-over waits for the hub to confirm its
/// packages.
const PAUSE_HANDOVER: Duration = Duration::from_secs(10 * 60);

impl Agents {
    /// Hold admission while the store records a pause, as the daemon
    /// starts.
    pub async fn keep_pause(&self) -> Result<()> {
        let since = self.store.read(|db| paused_at(db)).await?;
        self.agent_queue.pause(since);
        Ok(())
    }

    /// Since when the user paused this machine, none while it is not.
    pub fn paused_since(&self) -> Option<UnixTime> {
        self.agent_queue.paused_since()
    }

    /// Pause this machine, so it admits nothing new, keeping since when an
    /// earlier pause stands. Returns since when it is paused and the stop of
    /// its work to run, which refuses an unpause until it ends. The stop is
    /// none while an earlier pause's stop runs, which this one leaves to it.
    /// It waits for an unpause under way.
    pub async fn pause(&self) -> Result<(UnixTime, Option<PauseStop>)> {
        let _changing = self.claim_pause_change().await?;
        let stop = self.claims.try_take(Wanted::sole(ClaimKind::PauseStop));
        let stop = stop.await?.map(|claim| PauseStop { _claim: claim });
        let since = self
            .store
            .write(|tx| record_pause(tx, UnixTime::now()))
            .await?;
        self.agent_queue.pause(Some(since));
        Ok((since, stop))
    }

    /// Run the `stop` of the paused machine's work: stop every agent here,
    /// handing the spaces with something to do over, and end the CI jobs
    /// to rerun.
    pub async fn stop_for_pause(&self, daemon: &dyn Daemon, stop: PauseStop) {
        let _stopping = stop;
        let window = HandoverWindow::Own(PAUSE_HANDOVER);
        (self.stop_for_shutdown_of(daemon, Shutdown::Pause, window)).await;
    }

    /// Unpause this machine: admit work again, which restores the agents
    /// the pause stopped here, and retire the copies of the spaces it
    /// handed over. Returns since when it was paused, none when it was not;
    /// refused while the pause still stops work and hands spaces over,
    /// since a space it sends may then run here as well.
    pub async fn unpause(&self, daemon: &dyn Daemon) -> Result<Option<UnixTime>> {
        let _changing = self.claim_pause_change().await?;
        let was = self.store.write(clear_stopped_pause).await?;
        self.agent_queue.pause(None);
        if was.is_some() {
            self.stay_unless_shut_down(daemon).await;
        }
        Ok(was)
    }

    /// Claim the change of this machine's pause, which a pause holds while
    /// it records itself and takes its stop, and an unpause until it ends.
    async fn claim_pause_change(&self) -> Result<Claim> {
        self.claims.take(Wanted::sole(ClaimKind::PauseChange)).await
    }
}

/// The stop of a paused machine's work, claimed from the pause until it
/// ends, through which an unpause is refused.
pub struct PauseStop {
    _claim: Claim,
}

shoal_store::stored_record! {
    /// Since when this machine is paused.
    pub PauseRecord(StoredPause) in machine_pause.record;
    schema = crate::SCHEMA;
    samples = vec![StoredPause { paused_at: UnixTime::from_seconds(1_795_721_037) }];
}

/// What the pause's row keeps.
#[derive(Serialize, Deserialize, JsonSchema)]
pub struct StoredPause {
    paused_at: UnixTime,
}

/// Since when the store records this machine paused.
fn paused_at(tx: &Connection) -> Result<Option<UnixTime>> {
    let since = tx.query_row("SELECT record FROM machine_pause", [], |row| {
        row.get::<_, Json<PauseRecord>>(0)
    });
    Ok(since
        .optional()?
        .map(|record| record.into_inner().paused_at))
}

/// Record this machine paused from `now`, unless it already is; since when
/// it is.
fn record_pause(tx: &Write<'_>, now: UnixTime) -> Result<UnixTime> {
    tx.execute(
        "INSERT OR IGNORE INTO machine_pause(id,record) VALUES (1,?1)",
        params![Json::<PauseRecord>::new(StoredPause { paused_at: now })],
    )?;
    Ok(paused_at(tx)?.unwrap_or(now))
}

/// Forget this machine's pause, refused while its stop still claims this
/// machine's work; since when it was paused.
fn clear_stopped_pause(tx: &Write<'_>) -> Result<Option<UnixTime>> {
    if records::conflicts(tx, &Wanted::sole(ClaimKind::PauseStop))? {
        return Err(Refusal::new(
            Reason::NotReady,
            "this machine's pause still stops its work and hands its spaces over; shoal unpause works once the handed_over alert says where they went",
        )
        .into());
    }
    clear_pause(tx)
}

/// Forget this machine's pause; since when it was paused.
fn clear_pause(tx: &Write<'_>) -> Result<Option<UnixTime>> {
    let was = paused_at(tx)?;
    tx.execute("DELETE FROM machine_pause", [])?;
    Ok(was)
}

#[cfg(test)]
mod tests;
