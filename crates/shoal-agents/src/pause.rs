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

const PAUSE_HANDOVER: Duration = Duration::from_secs(10 * 60);
const FINISH_RETRY: Duration = Duration::from_secs(1);

impl Agents {
    pub async fn keep_pause(&self) -> Result<()> {
        let since = recorded_pause(&self.store.state()).map(|pause| pause.paused_at);
        self.agent_queue.pause(since);
        Ok(())
    }

    pub fn paused_since(&self) -> Option<UnixTime> {
        self.agent_queue.paused_since()
    }

    /// Keeps since when an earlier pause stands, and leaves the stop to that
    /// pause while its stop runs. The stop refuses an unpause until it ends.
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

    /// Waits for the wrappers that outlived the earlier daemon to reattach. Its
    /// claim leaves a pause meanwhile to this stop.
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

    /// Holds the stop until the store records it finished, which lets an unpause
    /// through.
    pub async fn stop_for_pause(&self, daemon: &dyn Daemon, stop: PauseStop) {
        let _stopping = stop;
        let window = HandoverWindow::Own(PAUSE_HANDOVER);
        (self.stop_for_shutdown_of(daemon, Shutdown::Pause, window)).await;
        while let Err(error) = self.store.write(finish_stop).await {
            log!("pause: the finished stop is not recorded, retrying: {error:#}");
            tokio::time::sleep(FINISH_RETRY).await;
        }
    }

    /// Refused while the pause still stops work and hands spaces over, since a
    /// space it sends may then run here as well.
    pub async fn unpause(&self, daemon: &dyn Daemon) -> Result<Option<UnixTime>> {
        let _changing = self.claim_pause_change().await?;
        let was = self.store.write(clear_stopped_pause).await?;
        self.agent_queue.pause(None);
        if was.is_some() {
            self.stay_unless_shut_down(daemon).await;
        }
        Ok(was)
    }

    /// A pause holds it while it records itself and takes its stop, and an
    /// unpause until it ends.
    async fn claim_pause_change(&self) -> Result<Claim> {
        self.claims.take(Wanted::sole(ClaimKind::PauseChange)).await
    }
}

pub struct PauseStop {
    _claim: Claim,
}

shoal_store::stored_record! {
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

const THE_PAUSE: &str = "machine";

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredPause {
    paused_at: UnixTime,
    /// A daemon that starts runs an unfinished stop again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    stopping: bool,
}

fn recorded_pause(state: &State) -> Option<StoredPause> {
    state.get::<PauseKind>(&Key::new(THE_PAUSE)).copied()
}

fn stop_unfinished(state: &State) -> bool {
    recorded_pause(state).is_some_and(|pause| pause.stopping)
}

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

fn finish_stop(tx: &Write<'_>) -> Result<()> {
    if let Some(pause) = recorded_pause(&tx.state()).filter(|pause| pause.stopping) {
        let stopping = false;
        tx.put(&PauseWriter::new(), StoredPause { stopping, ..pause });
    }
    Ok(())
}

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

fn clear_pause(tx: &Write<'_>) -> Result<Option<UnixTime>> {
    let was = recorded_pause(&tx.state()).map(|pause| pause.paused_at);
    tx.remove(&PauseWriter::new(), &Key::new(THE_PAUSE));
    Ok(was)
}

#[cfg(test)]
mod tests;
