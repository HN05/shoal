use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::priority::Priority;

use crate::model::{KeptLaunch, LaunchBlocker, QueuedStart};
use crate::state::BlockerKind;

pub struct Waiting {
    pub start: QueuedStart,
    pub blockers: Vec<Waited>,
    pub assignment_blockers: Vec<Vec<String>>,
    pub priority: Option<Priority>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Waited {
    pub kind: BlockerKind,
    pub target: String,
}

pub struct Failed {
    pub start: QueuedStart,
    pub error: String,
    /// It waits there for a resume, as when its space left this machine or came
    /// here.
    pub set_aside: bool,
    pub blockers: Vec<LaunchBlocker>,
    pub assignment_blockers: Vec<Vec<String>>,
    pub priority: Option<Priority>,
}

pub const HELD: &str = "the launch waited for work only its original queue can identify";
pub const HERE: &str = "it was to run in its caller's terminal";
pub const FORK: &str = "it was to fork a session that only the machine it was queued on holds";

impl Waiting {
    pub(super) fn kept(self) -> KeptLaunch {
        let (blockers, held) = carried_blockers(self.blockers);
        let failed = stays_behind(&self.start).or(held.then_some(HELD));
        KeptLaunch {
            start: self.start,
            blockers,
            assignment_blockers: self.assignment_blockers,
            priority: self.priority,
            failed: failed.map(str::to_owned),
        }
    }
}

pub fn kept(waiting: Option<Waiting>, failed: Option<Failed>) -> Option<KeptLaunch> {
    if let Some(waiting) = waiting {
        return Some(waiting.kept());
    }
    let Failed {
        start,
        error,
        set_aside,
        blockers,
        assignment_blockers,
        priority,
    } = failed?;
    let failed = match set_aside {
        true => stays_behind(&start).map(str::to_owned),
        false => Some(error),
    };
    Some(KeptLaunch {
        start,
        blockers,
        assignment_blockers,
        priority,
        failed,
    })
}

pub(super) fn saved_blockers(
    state: &shoal_store::State,
    entry: &shoal_ids::queue_entry_ids::QueueEntryId,
) -> Vec<LaunchBlocker> {
    let waited = super::store::waited_for(state, entry);
    carried_blockers(waited).0
}

fn carried_blockers(waited: Vec<Waited>) -> (Vec<LaunchBlocker>, bool) {
    let mut carried = Vec::new();
    let mut held = false;
    for Waited { kind, target } in waited {
        match kind {
            BlockerKind::Space => carried.push(LaunchBlocker::Space {
                space: target.into(),
            }),
            BlockerKind::Issue | BlockerKind::Pr | BlockerKind::CiRun => match target.parse() {
                Ok(item) => carried.push(LaunchBlocker::Item(item)),
                Err(_) => held = true,
            },
            BlockerKind::Launch => held = true,
            BlockerKind::Setup => {}
        }
    }
    (carried, held)
}

/// Another machine cannot start it as it is.
fn stays_behind(start: &QueuedStart) -> Option<&'static str> {
    if start.launch.here {
        return Some(HERE);
    }
    start.launch.fork.as_ref().map(|_| FORK)
}

pub fn read(state: &shoal_store::State, space: &SpaceId) -> Result<Option<KeptLaunch>> {
    let waiting = super::store::waiting_launch(state, space)?;
    let failed = super::failures::failed_launch_of_space(state, space)?;
    Ok(kept(waiting, failed))
}

#[cfg(test)]
mod tests;
