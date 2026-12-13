//! Resolving a thread with a typed outcome, or reopening it, and telling
//! the other side.
use super::ThreadTarget;
use crate::daemon::Records;
use crate::follow_ups::FollowUps;
use crate::refusal::{Reason, Refusal};
use crate::{Coordination, daemon::Daemon};
use anyhow::{Context as _, Result, bail, ensure};
use shoal_protocol::model::Located;
use shoal_protocol::protocol::{Body, Operation, ThreadMethod};
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::threads::{
    Outcome, OutcomeKind, Post, Resolution, Resolving, Sender, Side, Thread, ThreadNumber,
};
use shoal_store::Write;

use super::{
    delivery::{self, Party, Texts},
    rechecks::{self, Seen},
    records, settling,
};
use crate::item_numbers::ItemNumber;
use crate::scope::{Caller, Requester as _};

impl Coordination {
    /// Resolve the thread `target` names for `caller` as `resolving` says,
    /// or reopen it without an outcome, telling the other side.
    pub async fn resolve_thread(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        target: impl Into<ThreadTarget>,
        resolving: Resolving,
    ) -> Result<Thread> {
        let target = target.into();
        let thread = self.readable_thread(daemon, caller, target.number).await?;
        // The resolution goes to this thread's key, so the check holds for it.
        target.check(&thread)?;
        let side = self.ensure_resolves(daemon, caller, &thread).await?;
        let resolution = match resolving.outcome {
            None => {
                ensure!(
                    !thread.is_open(),
                    "thread {} is open; resolve it with an outcome",
                    thread.number.thread()
                );
                ensure!(!resolving.has_data(), "--undo takes no outcome data");
                None
            }
            Some(kind) => Some(
                self.resolution(daemon, caller, &thread, kind, resolving)
                    .await?,
            ),
        };
        if let Some(resolution) = &resolution {
            let agrees_itself = caller.agrees_for_reviewers();
            if settling::needs_agreement(&thread, side, &resolution.outcome, agrees_itself) {
                return self
                    .propose_settlement(daemon, caller, &thread, &resolution.outcome)
                    .await;
            }
        }
        let by = match Sender::of_party(&caller.space_id) {
            Sender::User => "the user".to_owned(),
            Sender::Space | Sender::Shoal => self.speaker(daemon, caller).await?.label(),
        };
        let (thread, follow_ups) = self
            .record_resolution(&thread, side, resolution, by)
            .await?;
        self.follow_up(daemon, follow_ups).await;
        Ok(thread)
    }

    /// Record `resolution` on `thread`, or reopen it without one, and tell
    /// the side across from `side`, which `by` resolved it for. The side
    /// must still be the party it was in `thread`; a thread reopened
    /// meanwhile stays as it is.
    pub(super) async fn record_resolution(
        &self,
        thread: &Thread,
        side: Side,
        resolution: Option<Resolution>,
        by: String,
    ) -> Result<(Thread, FollowUps)> {
        let (id, outside, seen) = (thread.id, self.records.clone(), Seen::of(thread));
        self.store
            .write(move |tx| {
                let current = records::reread(tx, id)?;
                rechecks::ensure_side_kept(&current, side, &seen)?;
                if resolution.is_none() && current.is_open() {
                    return Ok((current, FollowUps::default()));
                }
                records::set_resolution(tx, id, resolution.as_ref())?;
                let thread = records::reread(tx, id)?;
                // A reopened thread that waits keeps the space that opened
                // it, which a space reserved for removal takes no more.
                let opener = records::opener_here(&tx.state(), &thread);
                if let Some(opener) = opener.filter(|_| thread.is_waiting()) {
                    outside.spaces().require_taking_work(&tx.read(), opener)?;
                }
                let follow_ups = tell_resolution(tx, &*outside, &thread, side, &by)?;
                Ok((thread, follow_ups))
            })
            .await
    }

    /// The resolution `kind` with the data `resolving` names that `caller`
    /// gives `thread`.
    async fn resolution(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        thread: &Thread,
        kind: OutcomeKind,
        resolving: Resolving,
    ) -> Result<Resolution> {
        let Resolving {
            of, reason, issue, ..
        } = resolving;
        let of = match of {
            Some(of) => Some(self.duplicated(daemon, caller, thread, of).await?),
            None => None,
        };
        for (field, text) in [("reason", &reason), ("issue", &issue)] {
            if let Some(text) = text {
                crate::validate::message(text).with_context(|| format!("invalid {field}"))?;
            }
        }
        let outcome = Outcome::new(thread.kind, kind, of, reason, issue)?;
        Ok(Resolution {
            outcome,
            by: Sender::of_party(&caller.space_id),
            by_space: caller.space_id.clone().unless_root(),
            resolved_at: crate::time::UnixTime::now(),
        })
    }

    /// The thread `of`, which `caller` reads, that `thread` duplicates:
    /// one here other than `thread` by any of its numbers, else one on the
    /// machine that has its space. Its refusal names no absent space, so
    /// the daemon sends the request to no other machine, where `thread` is
    /// unknown.
    async fn duplicated(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        thread: &Thread,
        of: ThreadNumber,
    ) -> Result<ItemNumber> {
        let of = self.thread_number(daemon, caller, of).await?;
        let read = match self
            .readable_thread(daemon, caller, ThreadNumber::Full(of))
            .await
        {
            Err(error) if Refusal::absent_space(&error).is_some() => {
                thread_elsewhere(daemon, caller, of).await.map(|_| None)
            }
            read => read.map(|read| Some(read.id)),
        };
        let here = read.map_err(|error| refused_duplicate(of, error))?;
        ensure!(
            here != Some(thread.id),
            "a thread is no duplicate of itself"
        );
        Ok(of)
    }
}

/// The refusal of `of` as the thread another duplicates, for `error`: one
/// that names `--of` and keeps the reason, but names no absent space.
fn refused_duplicate(of: ItemNumber, error: anyhow::Error) -> anyhow::Error {
    let reason = Reason::of(&error).unwrap_or(Reason::NotFound);
    let error = error.context(format!("--of names thread {}", of.thread()));
    Refusal::wrap(reason, error)
}

/// The thread `number`, which `caller` reads, from the machine of the hub
/// that has its space.
async fn thread_elsewhere(
    daemon: &dyn Daemon,
    caller: &Caller,
    number: ItemNumber,
) -> Result<Thread> {
    let located = daemon
        .spaces()
        .space_anywhere(&SpaceSelector::Number(number.space))
        .await?;
    let Located::Elsewhere { machine, .. } = located else {
        bail!("no thread {} here", number.thread());
    };
    let operation = Operation::Thread(ThreadMethod::ShowThread {
        thread: ThreadNumber::Full(number),
    });
    match daemon
        .relay()
        .ask_machine(&machine, operation, caller)
        .await?
    {
        Body::SpaceThread(thread) => Ok(*thread),
        body => bail!("machine {} answered a thread with {body:?}", machine.name),
    }
}

/// Tell the side of `thread` across from `side`, which resolved or
/// reopened it as `by`, unless it heard nothing of it yet. A withdrawal
/// takes back that side's unread alerts instead, and tells it only when
/// it read one already. Returns what follows the resolution.
fn tell_resolution(
    tx: &Write<'_>,
    outside: &dyn Records,
    thread: &Thread,
    side: Side,
    by: &str,
) -> Result<FollowUps> {
    let mut follow_ups = delivery::changed();
    let Some(party) = Party::of(thread, side.other()) else {
        return Ok(follow_ups);
    };
    if !thread.posts.iter().any(Post::speaks) {
        return Ok(follow_ups);
    }
    let withdrawn = matches!(
        thread
            .resolution
            .as_ref()
            .map(|resolution| resolution.outcome.kind()),
        Some(OutcomeKind::Withdrawn)
    );
    if withdrawn && delivery::retract(tx, thread, &party)? {
        return Ok(follow_ups);
    }
    let texts = Texts::resolved(thread, by, &party);
    delivery::deliver(tx, outside, thread, None, &party, texts, &mut follow_ups)?;
    Ok(follow_ups)
}

#[cfg(test)]
mod tests;
