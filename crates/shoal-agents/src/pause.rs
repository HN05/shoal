//! The user pausing this machine until they unpause it. `docs/design/hub.md`
//! says what a pause stops and hands over.
use shoal_store::{Key, State, Write};
use std::time::Duration;

use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_daemon_base::claims::{Claim, ClaimKind, Wanted, records};
use shoal_protocol::time::UnixTime;

use crate::{
    Agents,
    daemon::Daemon,
    log,
    refusal::{Reason, Refusal},
    shutdown_stop::{HandoverWindow, Shutdown},
};

/// The longest a pause's hand-over waits for the hub to confirm its
/// packages.
const PAUSE_HANDOVER: Duration = Duration::from_secs(10 * 60);
/// How long a pause's stop waits to record itself finished again after the
/// store refused.
const FINISH_RETRY: Duration = Duration::from_secs(1);

impl Agents {
    /// Hold admission while the store records a pause, as the daemon
    /// starts.
    pub async fn keep_pause(&self) -> Result<()> {
        let since = recorded_pause(&self.store.state()).map(|pause| pause.paused_at);
        self.agent_queue.pause(since);
        Ok(())
    }

    /// Since when the user paused this machine, none while it is not.
    pub fn paused_since(&self) -> Option<UnixTime> {
        self.agent_queue.paused_since()
    }

    /// Pause this machine, so it admits nothing new, keeping since when an
    /// earlier pause stands. Returns since when it is paused and the stop of
    /// its work to run, which the pause records unfinished, refusing an
    /// unpause until it ends. The stop is none while an earlier pause's stop
    /// runs, which this one leaves to it. It waits for an unpause under way.
    pub async fn pause(&self) -> Result<(UnixTime, Option<PauseStop>)> {
        let _changing = self.claim_pause_change().await?;
        let stop = self.claims.try_take(Wanted::sole(ClaimKind::PauseStop));
        let stop = stop.await?.map(|claim| PauseStop { _claim: claim });
        let stops = stop.is_some();
        let since = self
            .store
            .write(move |tx| record_pause(tx, UnixTime::now(), stops))
            .await?;
        self.agent_queue.pause(Some(since));
        Ok((since, stop))
    }

    /// The stop of the paused machine's work that an earlier daemon left
    /// unfinished, to run again, once the wrappers that outlived that
    /// daemon reattached; none when no stop is unfinished. Its claim leaves
    /// a pause meanwhile to this stop.
    pub async fn unfinished_pause_stop(&self) -> Result<Option<PauseStop>> {
        let since = tokio::time::Instant::now();
        if !stop_unfinished(&self.store.state()) {
            return Ok(None);
        }
        let stop = self.claims.try_take(Wanted::sole(ClaimKind::PauseStop));
        let Some(claim) = stop.await? else {
            return Ok(None);
        };
        // A pause's own stop may have finished before this one took the claim.
        if !stop_unfinished(&self.store.state()) {
            return Ok(None);
        }
        self.await_reattachment(since).await;
        Ok(Some(PauseStop { _claim: claim }))
    }

    /// Run the `stop` of the paused machine's work: stop every agent here,
    /// handing the spaces with something to do over, and end the CI jobs
    /// to rerun. Then record the stop finished, which lets an unpause
    /// through, holding the stop until the store records it.
    pub async fn stop_for_pause(&self, daemon: &dyn Daemon, stop: PauseStop) {
        let _stopping = stop;
        let window = HandoverWindow::Own(PAUSE_HANDOVER);
        (self.stop_for_shutdown_of(daemon, Shutdown::Pause, window)).await;
        while let Err(error) = self.store.write(finish_stop).await {
            log!("pause: the finished stop is not recorded, retrying: {error:#}");
            tokio::time::sleep(FINISH_RETRY).await;
        }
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
    /// Since when this machine is paused, and whether the stop of its work
    /// is unfinished, of which it keeps one at most.
    pub(crate) PauseKind(StoredPause) kind machine_pause {
        fn key(_pause: &StoredPause) -> Key {
            Key::new(THE_PAUSE)
        }
    }
    schema = crate::SCHEMA;
    writer = PauseWriter;
    samples = [false, true]
        .map(|stopping| StoredPause {
            paused_at: UnixTime::from_seconds(1_795_721_037),
            stopping,
        })
        .to_vec();
}

/// The key of the machine's one pause.
const THE_PAUSE: &str = "machine";

/// What the pause's record keeps.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredPause {
    paused_at: UnixTime,
    /// The stop of the machine's work has not finished, so a daemon that
    /// starts runs it again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    stopping: bool,
}

/// The pause the store records of this machine.
fn recorded_pause(state: &State) -> Option<StoredPause> {
    state.get::<PauseKind>(&Key::new(THE_PAUSE)).copied()
}

/// Whether the recorded pause's stop of this machine's work is unfinished.
fn stop_unfinished(state: &State) -> bool {
    recorded_pause(state).is_some_and(|pause| pause.stopping)
}

/// Record this machine paused from `now`, unless it already is, with the
/// stop of its work unfinished once it `stops`; since when it is.
fn record_pause(tx: &Write<'_>, now: UnixTime, stops: bool) -> Result<UnixTime> {
    let earlier = recorded_pause(&tx.state());
    let pause = StoredPause {
        paused_at: earlier.map_or(now, |pause| pause.paused_at),
        stopping: stops || earlier.is_some_and(|pause| pause.stopping),
    };
    if earlier != Some(pause) {
        tx.put(&PauseWriter::new(), pause);
    }
    Ok(pause.paused_at)
}

/// Record the stop of the paused machine's work finished.
fn finish_stop(tx: &Write<'_>) -> Result<()> {
    if let Some(pause) = recorded_pause(&tx.state()).filter(|pause| pause.stopping) {
        let stopping = false;
        tx.put(&PauseWriter::new(), StoredPause { stopping, ..pause });
    }
    Ok(())
}

/// Forget this machine's pause, refused while its stop still claims this
/// machine's work or is unfinished; since when it was paused.
fn clear_stopped_pause(tx: &Write<'_>) -> Result<Option<UnixTime>> {
    let state = tx.state();
    if stop_unfinished(&state) || records::conflicts(&state, &Wanted::sole(ClaimKind::PauseStop)) {
        return Err(Refusal::new(
            Reason::NotReady,
            "Shoal is still stopping work and transferring spaces. Wait for the handed_over alert before running shoal unpause",
        )
        .into());
    }
    clear_pause(tx)
}

/// Forget this machine's pause; since when it was paused.
fn clear_pause(tx: &Write<'_>) -> Result<Option<UnixTime>> {
    let was = recorded_pause(&tx.state()).map(|pause| pause.paused_at);
    tx.remove(&PauseWriter::new(), &Key::new(THE_PAUSE));
    Ok(was)
}

#[cfg(test)]
mod tests;
