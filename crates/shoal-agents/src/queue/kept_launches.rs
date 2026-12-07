//! The launch of a space's agent that had yet to start, as the space's
//! removal record keeps it: one the resume of the space's agents queues, or
//! one kept failed, with why, for `shoal resume`.
use anyhow::Result;
use shoal_ids::space_ids::SpaceId;

use crate::model::{KeptLaunch, QueuedStart};

/// A launch that waits in the queue to start a space's agent.
pub struct Waiting {
    pub start: QueuedStart,
    /// A blocker other than its space's preparation holds it.
    pub held: bool,
}

/// A space's failed launch.
pub struct Failed {
    pub start: QueuedStart,
    pub error: String,
    /// It never failed: it waits there for a resume, as when its space left
    /// this machine or came here.
    pub set_aside: bool,
}

/// Why a waiting launch is kept failed when another blocker holds it.
pub const HELD: &str = "it waited for other work, which its space's record does not keep";
/// Why a waiting launch is kept failed when its caller's terminal runs it.
pub const HERE: &str = "it was to run in its caller's terminal";
/// Why a waiting launch is kept failed when it forks a session.
pub const FORK: &str = "it was to fork a session that only the machine it was queued on holds";

/// The launch the record of a space keeps: its `waiting` launch, else its
/// `failed` one. A launch that never failed waits for the resume of the
/// space's agents, unless what it waits for stays behind with the queue:
/// another blocker, its caller's terminal or a session to fork. That one is
/// kept failed, as one whose start failed is, so it still shows and its
/// space's coordinator hears of it.
pub fn kept(waiting: Option<Waiting>, failed: Option<Failed>) -> Option<KeptLaunch> {
    if let Some(Waiting { start, held }) = waiting {
        let failed = stays_behind(&start).or(held.then_some(HELD));
        let failed = failed.map(str::to_owned);
        return Some(KeptLaunch { start, failed });
    }
    let Failed {
        start,
        error,
        set_aside,
    } = failed?;
    let failed = match set_aside {
        true => stays_behind(&start).map(str::to_owned),
        false => Some(error),
    };
    Some(KeptLaunch { start, failed })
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
pub fn read(db: &rusqlite::Connection, space: &SpaceId) -> Result<Option<KeptLaunch>> {
    let waiting = super::store::waiting_launch(db, space)?;
    let failed = super::failures::failed_launch_of_space(db, space)?;
    Ok(kept(waiting, failed))
}

#[cfg(test)]
mod tests;
