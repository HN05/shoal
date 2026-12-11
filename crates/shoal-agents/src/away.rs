//! The user walking away from this machine and coming back, which the daemon
//! reads from the platform. `docs/design/hub.md` says what `keep_awake` does
//! then.
use std::{
    collections::HashSet,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

use anyhow::Result;
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
use shoal_protocol::state::ExecutionState;
use shoal_protocol::{hub::packages::Leaving, keep_awake::KeepAwake};
use shoal_store::{Read, State, agent_states};
use tokio::{sync::watch, time::Instant};

use crate::{
    Agents,
    daemon::Daemon,
    execution::recovery::{RecordExt as _, SavedValue},
    model::Space,
    queue::store::{carried_launches, restoring, starting_launches, uncarried_launches},
    saved_agents,
    shutdown_stop::{HandoverWindow, Shutdown},
    state::AgentState,
    state::WorkspaceState,
    turn_state,
};

/// The longest a hand-over once the user walked away holds the machine
/// awake for the hub to confirm its packages.
const AWAY_HANDOVER: Duration = Duration::from_secs(10 * 60);

/// Where the user is, as `keep_awake` acts on it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Presence {
    /// They walked away under a `keep_awake` that admits nothing new then.
    pub away: bool,
    /// The spaces with something to do are going to other machines.
    pub handing_over: bool,
    /// A hand-over finished since the user was last here.
    pub handed_over: bool,
}

/// What [`Agents`] keeps of the user's presence.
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

    /// Whether a hand-over finished since the user was last here, which
    /// from now on none has.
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
    /// The user's presence, which keep-awake follows.
    pub fn presence(&self) -> watch::Receiver<Presence> {
        self.presences.presence.subscribe()
    }

    /// The user is `away` from this machine, or back, under a `keep_awake`
    /// that admits nothing new while they are away; the daemon says so at
    /// each reading. Under `handover`, the spaces with something to do go
    /// to other machines once; once the user is back, this machine admits
    /// work again and retires the copies of those that went.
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

    /// Hand the spaces with something to do over before the machine sleeps
    /// by `deadline`, under `keep_awake = "handover"`, as when the user
    /// walks away. A hand-over already under way since they walked away
    /// goes on as it can: the sleep's notice to the hub does not wait for it.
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

    /// Stop the spaces with something to do and hand them over within
    /// `window`, holding the machine awake meanwhile, unless they went
    /// since the user was last here or this machine hands nothing over.
    async fn hand_over_once(&self, daemon: &dyn Daemon, why: Shutdown, window: HandoverWindow) {
        let handing = self.presences.handing.lock().await;
        (self.hand_over_holding(daemon, handing, why, window)).await;
    }

    /// [`Self::hand_over_once`] while `handing` keeps any other from
    /// starting, then act on a return that came meanwhile.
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

    /// Stop the spaces with something to do and hand them over within
    /// `window`, unless a hand-over finished since the user was last here or
    /// this machine hands nothing over.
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

    /// Admit work again once the user is back after a hand-over, or the
    /// machine woke from a sleep that handed spaces over, retiring the
    /// copies of the spaces that went, unless a shutdown stopped work since.
    /// A hand-over under way, such as one a sleep froze, comes back once it
    /// ends, so the wake does not wait for it.
    pub async fn come_back(&self, daemon: &dyn Daemon) {
        self.presences.returned.store(true, Ordering::SeqCst);
        // Recorded first, so a hand-over that ends meanwhile acts on it.
        let Ok(handing) = self.presences.handing.try_lock() else {
            return;
        };
        self.act_on_return(daemon, handing).await;
    }

    /// Admit work again after a hand-over, once the user came back or the
    /// machine woke, while `_handing` keeps any hand-over from starting.
    async fn act_on_return(&self, daemon: &dyn Daemon, _handing: tokio::sync::MutexGuard<'_, ()>) {
        if self.presences.returned.swap(false, Ordering::SeqCst)
            && self.presences.take_handed_over()
        {
            self.stay_unless_shut_down(daemon).await;
        }
    }

    /// Whether a walk-away would hand work over now: this machine hands its
    /// spaces over, and a space has something to do.
    pub(crate) async fn hands_work_over(&self, daemon: &dyn Daemon) -> Result<bool> {
        if !daemon.handovers().hands_over(Leaving::Away).await {
            return Ok(false);
        }
        Ok(!self.spaces_to_hand_over(daemon).await?.is_empty())
    }

    /// The spaces a hand-over once the user walked away takes: those with
    /// something to do, as [`spaces_with_work`] reads them.
    pub(crate) async fn spaces_to_hand_over(
        &self,
        daemon: &dyn Daemon,
    ) -> Result<HashSet<SpaceId>> {
        let present = daemon.spaces().present_spaces().await?;
        (self.store)
            .read(move |db| spaces_with_work(db, &present))
            .await
    }

    /// Those of `spaces` with a restore, requested, queued or starting, of an
    /// agent its record says stopped mid-turn, as one whose turn it never
    /// reported counts. A stop saves an idle agent to restore too, so the
    /// record tells the work from the rest. A done space's restores wait for
    /// `shoal resume`.
    pub(crate) async fn stopped_mid_turn(&self, spaces: &[Space]) -> Result<HashSet<SpaceId>> {
        let spaces: Vec<&Space> = spaces.iter().filter(|space| !space.done()).collect();
        // The queue enters a requested restore before it deletes the
        // request, so the requests go first.
        let spaces: Vec<SpaceId> = spaces.iter().map(|space| space.id.clone()).collect();
        (self.store)
            .read(move |db| {
                let mut restores = Vec::new();
                for space in &spaces {
                    let requested = saved_agents::rows::restore_requests(db.state(), space);
                    let requested = requested.into_iter().map(|(execution, _)| Some(execution));
                    restores.extend(requested.map(|execution| (space.clone(), execution)));
                }
                let queued = restoring(db.state()).into_iter();
                let queued = queued.map(|(space, execution)| (space, Some(execution)));
                restores.extend(queued.filter(|(id, _)| spaces.contains(id)));
                let mut mid_turn = HashSet::new();
                for (id, execution) in restores {
                    if restores_mid_turn(db.state(), execution.as_ref()) {
                        mid_turn.insert(id);
                    }
                }
                Ok(mid_turn)
            })
            .await
    }
}

/// The spaces with something to do among the `present` ones, in one read
/// of the store, so work that moves from one stage to the next meanwhile
/// shows in one of them: an agent that works on a turn or starts, a launch
/// that waits in the queue as another machine could queue it, and an
/// agent's restore that a wrapper requested, or that waits in the queue or
/// starts. A space whose launch no package carries stays here with it. A
/// hand-over holds the queue first, so nothing starts meanwhile.
fn spaces_with_work(db: &Read<'_>, present: &[Space]) -> Result<HashSet<SpaceId>> {
    let state = db.state();
    let starting = starting_agents(state);
    let (launching, held) = launches_here(db, &starting)?;
    let mut spaces = working_spaces(state);
    spaces.extend(starting);
    spaces.extend(launches_to_hand_over(present, &launching));
    spaces.extend(restores_requested(state, present));
    spaces.extend(restoring(state).into_iter().map(|(id, _)| id));
    spaces.retain(|space| !held.contains(space));
    Ok(spaces)
}

/// The spaces whose agent works on a turn.
fn working_spaces(state: &State) -> HashSet<SpaceId> {
    (turn_state::all(state).into_iter())
        .filter(|(_, state)| *state == AgentState::Working)
        .map(|(id, _)| id)
        .collect()
}

/// The spaces whose agent registered and has yet to start or report its
/// state, as once a launch or a restore the queue admitted registered,
/// whose queue entry is gone by then. An agent whose tool reports no state
/// counts only until it starts.
fn starting_agents(state: &State) -> HashSet<SpaceId> {
    (shoal_store::executions::all(state).into_iter())
        .filter(|execution| execution.details.agent.is_some())
        .filter(|execution| execution.state == ExecutionState::Running)
        .filter(|execution| execution.details.child.is_none())
        .filter(|execution| agent_states::of_execution(state, &execution.id).is_none())
        .map(|execution| execution.space_id.clone())
        .collect()
}

/// Those of `spaces` whose agent's restore a wrapper requested and the
/// queue has yet to take, as once a stop saved it. A done space's
/// requests wait for `shoal resume`, so it has nothing to do.
fn restores_requested(state: &State, spaces: &[Space]) -> Vec<SpaceId> {
    (spaces.iter())
        .filter(|space| !space.done())
        .filter(|space| !saved_agents::rows::restore_requests(state, &space.id).is_empty())
        .map(|space| space.id.clone())
        .collect()
}

/// The spaces whose agent's launch waits in the queue as another machine
/// could queue it, and those whose launch no package carries: one that
/// waits otherwise, or one the queue admitted whose agent has yet to
/// register here, unlike those of the `starting` agents.
fn launches_here(
    db: &Read<'_>,
    starting: &HashSet<SpaceId>,
) -> Result<(HashSet<SpaceId>, HashSet<SpaceId>)> {
    let launching: HashSet<SpaceId> = carried_launches(db.state())?.into_keys().collect();
    let mut held = uncarried_launches(db.state())?;
    let admitted = starting_launches(db.state()).into_iter();
    held.extend(admitted.filter(|space| !starting.contains(space)));
    Ok((launching, held))
}

/// Those of `spaces` among `launching` that a package holds as they are:
/// a chat, or a workspace whose worktree is ready, since the package carries
/// its files. A done space's launch waits for the user.
fn launches_to_hand_over<'a>(
    spaces: &'a [Space],
    launching: &'a HashSet<SpaceId>,
) -> impl Iterator<Item = SpaceId> + 'a {
    (spaces.iter())
        .filter(|space| launching.contains(&space.id) && !space.done())
        .filter(|space| {
            (space.worktree()).is_none_or(|worktree| worktree.state == WorkspaceState::Ready)
        })
        .map(|space| space.id.clone())
}

/// Whether the restore of `execution` continues a turn: one whose record
/// says its agent stopped mid-turn, or that names no execution or record to
/// tell.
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
