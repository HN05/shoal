//! The `shoal run` commands and seed builds the queue lists: those that
//! wait, as its entries, and those that run, with what they reserve. Each
//! is named after its space: a command's the space it runs in, a seed
//! build's its task space.
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{space_names::SpaceName, time::UnixTime};
use shoal_store::State;

use crate::model::{QueueEntry, RunningBuild};
use crate::queue::state::{MeasuredKind, OneShotWork, RunningOneShot, WaitingOneShot};
use crate::state::{QueueKind, QueueState};

pub(super) fn waiting(state: &State, oneshots: Vec<WaitingOneShot>) -> Vec<QueueEntry> {
    let mut entries = Vec::new();
    for oneshot in oneshots {
        let OneShotWork::Measured(measured) = oneshot.work else {
            continue;
        };
        let serving = oneshot.serving.map(|serving| serving.space);
        let Some((kind, space, name, command)) = named(state, &measured.kind, serving) else {
            continue;
        };
        entries.push(QueueEntry {
            id: oneshot.id,
            kind,
            repository_id: Some(oneshot.repository),
            name,
            agent: crate::agent::Agent::unchecked(String::new()),
            mode: None,
            narrowing: Default::default(),
            issue_title: None,
            state: QueueState::Queued,
            position: None,
            created_at: oneshot.requested_at,
            space_id: Some(space),
            execution: None,
            queued_by: None,
            blockers: Vec::new(),
            wait: None,
            job: None,
            command,
            estimate: measured.estimate,
            rank: None,
            error: None,
        });
    }
    entries
}

/// The running `oneshots` as `shoal queue` lists them at `now`.
pub(super) fn running(
    state: &State,
    oneshots: Vec<RunningOneShot>,
    now: UnixTime,
) -> Vec<RunningBuild> {
    let running = oneshots.into_iter().filter_map(|oneshot| {
        let end = oneshot.end(now);
        let (kind, space_id, name, runs) = named(state, &oneshot.measured.kind, oneshot.serving)?;
        Some(RunningBuild {
            kind,
            repository_id: oneshot.repository,
            space_id,
            name,
            runs,
            reservation: oneshot.reservation,
            end,
            machine: None,
            repository: None,
        })
    });
    running.collect()
}

/// A command's or seed build's kind, its space and that space's name, and
/// a command's key; none for a command that serves no space, or whose
/// space is gone.
fn named(
    state: &State,
    kind: &MeasuredKind,
    serving: Option<SpaceId>,
) -> Option<(QueueKind, SpaceId, SpaceName, Option<String>)> {
    let (kind, space, command) = match (kind, serving) {
        (MeasuredKind::Command(command), Some(space)) => {
            (QueueKind::Command, space, Some(command.to_string()))
        }
        (MeasuredKind::SeedBuild(space), _) => (QueueKind::SeedBuild, space.clone(), None),
        (MeasuredKind::Command(_), None) => return None,
    };
    let name = shoal_store::space_records::name_of(state, &space)?;
    Some((kind, space, name, command))
}
