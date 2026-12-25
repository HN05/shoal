use std::{
    collections::HashSet,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

use anyhow::Result;
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
use shoal_protocol::{hub::packages::Leaving, keep_awake::KeepAwake};
use shoal_store::State;
use tokio::{sync::watch, time::Instant};

use crate::{
    Agents,
    daemon::Daemon,
    execution::recovery::{RecordExt as _, SavedValue},
    model::Space,
    queue::store::restoring,
    saved_agents,
    shutdown_stop::{HandoverWindow, Shutdown},
};

pub(crate) mod work;

const AWAY_HANDOVER: Duration = Duration::from_secs(10 * 60);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Presence {
    pub away: bool,
    pub handing_over: bool,
    pub handed_over: bool,
}

pub struct Presences {
    presence: watch::Sender<Presence>,
    /// Held through a hand-over, so one runs at a time.
    handing: tokio::sync::Mutex<()>,
    /// The user came back, or the machine woke, and no hand-over has acted
    /// on it yet: one under way then acts on it once it ends.
    returned: AtomicBool,
}

impl Default for Presences {
    fn default() -> Self {
        Self {
            presence: watch::Sender::new(Presence::default()),
            handing: Default::default(),
            returned: Default::default(),
        }
    }
}

impl Presences {
    fn current(&self) -> Presence {
        *self.presence.borrow()
    }

    fn take_handed_over(&self) -> bool {
        let mut handed_over = false;
        self.set(|presence| handed_over = std::mem::take(&mut presence.handed_over));
        handed_over
    }

    fn set(&self, change: impl FnOnce(&mut Presence)) {
        self.presence.send_if_modified(|presence| {
            let before = *presence;
            change(presence);
            *presence != before
        });
    }
}

impl Agents {
    pub fn presence(&self) -> watch::Receiver<Presence> {
        self.presences.presence.subscribe()
    }

    pub async fn user_away(&self, daemon: &dyn Daemon, away: bool) {
        self.agent_queue.away(away);
        self.presences.set(|presence| presence.away = away);
        match away {
            true if self.keep_awake() == KeepAwake::Handover => {
                let window = HandoverWindow::Own(AWAY_HANDOVER);
                self.hand_over_once(daemon, Shutdown::Away, window).await;
            }
            true => {}
            false => self.come_back(daemon).await,
        }
    }

    /// A hand-over already under way since they walked away goes on as it can:
    /// the sleep's notice to the hub does not wait for it.
    pub async fn hand_over_before_sleep(&self, daemon: &dyn Daemon, deadline: Instant) {
        if self.keep_awake() != KeepAwake::Handover {
            return;
        }
        let Ok(handing) = self.presences.handing.try_lock() else {
            return;
        };
        let window = HandoverWindow::Until(deadline);
        (self.hand_over_holding(daemon, handing, Shutdown::Sleep, window)).await;
    }

    async fn hand_over_once(&self, daemon: &dyn Daemon, why: Shutdown, window: HandoverWindow) {
        let handing = self.presences.handing.lock().await;
        (self.hand_over_holding(daemon, handing, why, window)).await;
    }

    async fn hand_over_holding(
        &self,
        daemon: &dyn Daemon,
        handing: tokio::sync::MutexGuard<'_, ()>,
        why: Shutdown,
        window: HandoverWindow,
    ) {
        self.hand_over_unless_handed(daemon, why, window).await;
        self.act_on_return(daemon, handing).await;
    }

    async fn hand_over_unless_handed(
        &self,
        daemon: &dyn Daemon,
        why: Shutdown,
        window: HandoverWindow,
    ) {
        if self.presences.current().handed_over
            || !daemon.handovers().hands_over(Leaving::Away).await
        {
            return;
        }
        self.presences.set(|presence| presence.handing_over = true);
        self.stop_for_shutdown_of(daemon, why, window).await;
        self.presences.set(|presence| {
            presence.handing_over = false;
            presence.handed_over = true;
        });
    }

    pub async fn come_back(&self, daemon: &dyn Daemon) {
        self.presences.returned.store(true, Ordering::SeqCst);
        // Recorded first, so a hand-over that ends meanwhile acts on it.
        let Ok(handing) = self.presences.handing.try_lock() else {
            return;
        };
        self.act_on_return(daemon, handing).await;
    }

    async fn act_on_return(&self, daemon: &dyn Daemon, _handing: tokio::sync::MutexGuard<'_, ()>) {
        if self.presences.returned.swap(false, Ordering::SeqCst)
            && self.presences.take_handed_over()
        {
            self.stay_unless_shut_down(daemon).await;
        }
    }

    pub(crate) async fn spaces_to_hand_over(
        &self,
        daemon: &dyn Daemon,
    ) -> Result<HashSet<SpaceId>> {
        let present = daemon.spaces().present_spaces().await?;
        let open = (present.into_iter())
            .filter(|space| !space.done())
            .map(|space| space.id)
            .collect();
        work::spaces_with_work(&self.store.state(), &open)
    }

    /// A stop saves an idle agent to restore too, so the record tells the work
    /// from the rest. A done space's restores wait for `shoal resume`.
    pub(crate) async fn stopped_mid_turn(&self, spaces: &[Space]) -> Result<HashSet<SpaceId>> {
        let spaces: Vec<&Space> = spaces.iter().filter(|space| !space.done()).collect();
        // The queue enters a requested restore before it deletes the
        // request, so the requests go first.
        let spaces: Vec<SpaceId> = spaces.iter().map(|space| space.id.clone()).collect();
        let state = self.store.state();
        let mut restores = Vec::new();
        for space in &spaces {
            let requested = saved_agents::rows::restore_requests(&state, space);
            let requested = requested.into_iter().map(|(execution, _)| Some(execution));
            restores.extend(requested.map(|execution| (space.clone(), execution)));
        }
        let queued = restoring(&state).into_iter();
        let queued = queued.map(|(space, execution)| (space, Some(execution)));
        restores.extend(queued.filter(|(id, _)| spaces.contains(id)));
        let mut mid_turn = HashSet::new();
        for (id, execution) in restores {
            if restores_mid_turn(&state, execution.as_ref()) {
                mid_turn.insert(id);
            }
        }
        Ok(mid_turn)
    }
}

fn restores_mid_turn(state: &State, execution: Option<&ExecutionId>) -> bool {
    let Some(execution) = execution else {
        return true;
    };
    match saved_agents::rows::of_execution(state, execution) {
        Some((_, entry)) => match entry.value {
            SavedValue::Stopped(record) => !record.between_turns(),
            _ => true,
        },
        None => true,
    }
}

#[cfg(test)]
mod tests;
