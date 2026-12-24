//! `shoal queue start` follows the waiting work it starts when that work
//! moves between a machine's queue and the hub's pool before the start
//! reaches it, as a machine gives a CI job back to the pool.
use anyhow::{Result, anyhow};
use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_protocol::{hub::Machine, model::QueueTarget, space_names::SpaceSelector};

use crate::{client::connection::not_found, state::QueueKind};

/// How many times a start follows its work to a new place before it gives
/// up.
const MOVES: usize = 3;

/// What a start does: ask for the start of its target, and find again
/// where the work of a target waits now.
pub(super) trait Starts {
    type Started;
    async fn start(&self, target: &QueueTarget) -> Result<Self::Started>;
    /// The selector that names the work of the entry `target` lists, with
    /// its space's number where it has one.
    async fn work(&self, target: &QueueTarget) -> Option<SpaceSelector>;
    async fn resolve(&self, work: &SpaceSelector) -> Result<QueueTarget>;
    /// The flag of the start that does not apply to `target`.
    fn unfit(&self, target: &QueueTarget) -> Option<&'static str>;
}

/// Start `target`, and again wherever its work waits once a refusal says
/// that it no longer waits there, at most [`MOVES`] times.
pub(super) async fn start<S: Starts>(starts: &S, mut target: QueueTarget) -> Result<S::Started> {
    let mut followed = 0;
    loop {
        let error = match starts.start(&target).await {
            Ok(started) => return Ok(started),
            Err(error) => error,
        };
        let work = match moves(&target) && not_found(&error) {
            true => starts.work(&target).await,
            false => None,
        };
        let Some(work) = work else {
            return Err(error);
        };
        let now = starts.resolve(&work).await;
        match after_failure(&work, &target, error, now, followed < MOVES) {
            Next::Start(moved) => match starts.unfit(&moved) {
                Some(flag) => return Err(unfit(&work, &moved, flag)),
                None => (target, followed) = (moved, followed + 1),
            },
            Next::Refuse(error) => return Err(error),
        }
    }
}

/// Whether a start of `target` may follow its work when it fails: a CI
/// job or an agent's launch, which move between the pool and a machine's
/// queue, and which alone their space names among its entries.
fn moves(target: &QueueTarget) -> bool {
    match target {
        QueueTarget::Pooled(_) => true,
        QueueTarget::Entry(listed) => {
            matches!(listed.entry.kind, QueueKind::Job | QueueKind::Launch)
        }
    }
}

#[derive(Debug)]
enum Next {
    Start(QueueTarget),
    Refuse(anyhow::Error),
}

/// What follows a start of `tried` that failed with `error`, now that the
/// selector `work` names `now`: a start where the work moved to, else the
/// refusal that names the work and where it waits. Once `follows` is false
/// the work moved too often to follow again.
fn after_failure(
    work: &SpaceSelector,
    tried: &QueueTarget,
    error: anyhow::Error,
    now: Result<QueueTarget>,
    follows: bool,
) -> Next {
    let from = Place::of(tried);
    let now = match now {
        Ok(now) => now,
        Err(gone) if not_found(&gone) => {
            let message = format!(
                "{work} no longer waits in any queue: it last waited in {from}, which started it or gave it up; shoal status {work} shows where it is"
            );
            return Next::Refuse(anyhow!(message));
        }
        Err(unknown) => {
            let finding = format!("{work} left {from}, and finding where it waits now failed");
            return Next::Refuse(unknown.context(finding));
        }
    };
    let to = Place::of(&now);
    if to == from {
        return Next::Refuse(error);
    }
    if !follows {
        let message = format!(
            "{work} kept moving as it started and now waits in {to}; shoal queue start {work} starts it there"
        );
        return Next::Refuse(anyhow!(message));
    }
    Next::Start(now)
}

/// The refusal of `work`, which moved to `moved`, where the start's `flag`
/// does not apply.
fn unfit(work: &SpaceSelector, moved: &QueueTarget, flag: &str) -> anyhow::Error {
    let to = Place::of(moved);
    anyhow!(
        "{work} moved to {to} as it started, where {flag} does not apply; shoal queue start {work} without {flag} starts it there"
    )
}

/// Where waiting work waits.
#[derive(Debug, PartialEq, Eq)]
enum Place<'a> {
    Pool,
    Queue {
        machine: Option<&'a Machine>,
        entry: &'a QueueEntryId,
    },
}

impl<'a> Place<'a> {
    fn of(target: &'a QueueTarget) -> Self {
        match target {
            QueueTarget::Pooled(_) => Self::Pool,
            QueueTarget::Entry(listed) => Self::Queue {
                machine: listed.elsewhere(),
                entry: &listed.entry.id,
            },
        }
    }
}

impl std::fmt::Display for Place<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Pool => f.write_str("the hub's pool"),
            Self::Queue {
                machine: Some(machine),
                ..
            } => write!(f, "machine {}'s queue", machine.name),
            Self::Queue { machine: None, .. } => f.write_str("this machine's queue"),
        }
    }
}

#[cfg(test)]
mod tests;
