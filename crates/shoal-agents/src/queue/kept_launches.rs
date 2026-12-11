//! The launch of a space's agent that had yet to start, as the space's
//! removal record keeps it: one the resume of the space's agents queues, or
//! one kept failed, with why, for `shoal resume`.
use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::priority::Priority;

use crate::forge::items::reference::ItemRef;
use crate::model::{KeptLaunch, QueuedStart};
use crate::state::BlockerKind;

/// A launch that waits in the queue to start a space's agent.
pub struct Waiting {
    pub start: QueuedStart,
    /// What it waits for besides its space's preparation.
    pub blockers: Vec<Waited>,
    pub priority: Option<Priority>,
}

/// One blocker of a waiting launch, as the queue records it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Waited {
    pub kind: BlockerKind,
    pub target: String,
}

/// A space's failed launch.
pub struct Failed {
    pub start: QueuedStart,
    pub error: String,
    /// It never failed: it waits there for a resume, as when its space left
    /// this machine or came here.
    pub set_aside: bool,
    /// The URLs of the issues, PRs and CI runs its resume waits for.
    pub blockers: Vec<ItemRef>,
    pub priority: Option<Priority>,
}

/// Why a waiting launch is kept failed when it waits for a space or a
/// queued agent, which only this machine's queue follows.
pub const HELD: &str = "it waited for a space or a queued agent, which only the queue of the machine it was queued on follows";
/// Why a waiting launch is kept failed when its caller's terminal runs it.
pub const HERE: &str = "it was to run in its caller's terminal";
/// Why a waiting launch is kept failed when it forks a session.
pub const FORK: &str = "it was to fork a session that only the machine it was queued on holds";

/// The launch the record of a space keeps: its `waiting` launch, else its
/// `failed` one, with its priority and the issues, PRs and CI runs it waits
/// for. A launch that never failed waits for the resume of the space's
/// agents, unless what it needs stays behind with the queue: a space or a
/// queued agent it waits for, its caller's terminal or a session to fork.
/// That one is kept failed, as one whose start failed is, so it still shows
/// and its space's coordinator hears of it.
pub fn kept(waiting: Option<Waiting>, failed: Option<Failed>) -> Option<KeptLaunch> {
    if let Some(Waiting {
        start,
        blockers,
        priority,
    }) = waiting
    {
        let (blockers, held) = carried_blockers(blockers);
        let failed = stays_behind(&start).or(held.then_some(HELD));
        let failed = failed.map(str::to_owned);
        return Some(KeptLaunch {
            start,
            blockers,
            priority,
            failed,
        });
    }
    let Failed {
        start,
        error,
        set_aside,
        blockers,
        priority,
    } = failed?;
    let failed = match set_aside {
        true => stays_behind(&start).map(str::to_owned),
        false => Some(error),
    };
    Some(KeptLaunch {
        start,
        blockers,
        priority,
        failed,
    })
}

/// The URLs of the blockers of `waited` that another machine's queue can
/// wait for, the issues, PRs and CI runs, and whether any stays behind: a
/// space or a queued agent.
fn carried_blockers(waited: Vec<Waited>) -> (Vec<ItemRef>, bool) {
    let mut carried = Vec::new();
    let mut held = false;
    for Waited { kind, target } in waited {
        match carried_blocker(kind, &target) {
            Some(blocker) => carried.push(blocker),
            None => held |= kind != BlockerKind::Setup,
        }
    }
    (carried, held)
}

/// The URL of the blocker `kind` and `target` record, where it can leave
/// this queue.
fn carried_blocker(kind: BlockerKind, target: &str) -> Option<ItemRef> {
    match kind {
        BlockerKind::Issue | BlockerKind::Pr | BlockerKind::CiRun => target.parse().ok(),
        BlockerKind::Space | BlockerKind::Launch | BlockerKind::Setup => None,
    }
}

/// What of `start` only this machine's queue holds, which another machine
/// cannot start as it is.
fn stays_behind(start: &QueuedStart) -> Option<&'static str> {
    if start.launch.here {
        return Some(HERE);
    }
    start.launch.fork.as_ref().map(|_| FORK)
}

/// The launch the record of `space` keeps, as [`kept`] says.
pub fn read(db: &shoal_store::Read<'_>, space: &SpaceId) -> Result<Option<KeptLaunch>> {
    let waiting = super::store::waiting_launch(db.state(), space)?;
    let failed = super::failures::failed_launch_of_space(db.state(), space)?;
    Ok(kept(waiting, failed))
}

#[cfg(test)]
mod tests;
