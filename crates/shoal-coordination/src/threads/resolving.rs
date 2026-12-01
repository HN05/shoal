//! Resolving a thread with a typed outcome, or reopening it, and telling
//! the other side.
use crate::daemon::Records;
use crate::{Coordination, daemon::Daemon};
use anyhow::{Context as _, Result, ensure};
use shoal_protocol::threads::{
    Outcome, OutcomeKind, Post, Resolution, Resolving, Sender, Side, Thread, ThreadNumber,
};
use shoal_store::Write;

use super::{
    delivery::{self, Delivered, Party, Texts},
    rechecks::{self, Seen},
    records,
};
use crate::scope::Caller;

impl Coordination {
    /// Resolve the thread `number` for `caller` as `resolving` says, or
    /// reopen it without an outcome, telling the other side. A finding's
    /// thread changes its repository's false positives first, which go
    /// back when the resolution cannot be recorded.
    pub async fn resolve_thread(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        number: ThreadNumber,
        resolving: Resolving,
    ) -> Result<Thread> {
        let thread = self.readable_thread(daemon, caller, number).await?;
        let side = self.ensure_resolves(daemon, caller, &thread).await?;
        let resolution = match resolving.outcome {
            None => {
                ensure!(
                    !thread.is_open(),
                    "thread {} is open; resolve it with an outcome",
                    thread.number
                );
                ensure!(!resolving.has_data(), "--undo takes no outcome data");
                None
            }
            Some(kind) => Some(
                self.resolution(daemon, caller, &thread, kind, resolving)
                    .await?,
            ),
        };
        let by = match caller.scoped() {
            Some(caller) => self.speaker(daemon, caller).await?.label(),
            None => "the user".to_owned(),
        };
        let outcome = resolution.as_ref().map(|resolution| &resolution.outcome);
        let kept = match super::findings::is_finding(&thread) {
            true => {
                (daemon
                    .reviews()
                    .keep_false_positive(thread.clone(), outcome.cloned()))
                .await?
            }
            false => None,
        };
        let recorded = self.record_resolution(&thread, side, resolution, by).await;
        if let (Err(_), Some(kept)) = (&recorded, kept) {
            kept.undo().await?;
        }
        let (thread, delivered) = recorded?;
        self.announce_threads(daemon, delivered).await;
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
    ) -> Result<(Thread, Delivered)> {
        let (id, outside, seen) = (thread.id, self.records.clone(), Seen::of(thread));
        self.store
            .write(move |tx| {
                let current = records::reread(tx, id)?;
                rechecks::ensure_side_kept(&current, side, &seen)?;
                if resolution.is_none() && current.is_open() {
                    return Ok((current, Delivered::default()));
                }
                records::set_resolution(tx, id, resolution.as_ref())?;
                let thread = records::reread(tx, id)?;
                // A reopened thread that waits keeps the space that opened
                // it, which a space reserved for removal takes no more.
                if thread.is_waiting() && thread.opener == Sender::Space {
                    outside.spaces().require_taking_work(tx, &thread.space_id)?;
                }
                let delivered = tell_resolution(tx, &*outside, &thread, side, &by)?;
                Ok((thread, delivered))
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
            Some(of) => {
                let of = self.readable_thread(daemon, caller, of).await?;
                ensure!(of.id != thread.id, "a thread is no duplicate of itself");
                Some(of.number)
            }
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
            by: match caller.scoped() {
                Some(_) => Sender::Space,
                None => Sender::User,
            },
            by_space: caller.scoped().map(|caller| caller.space_id.clone()),
            resolved_at: crate::time::UnixTime::now(),
        })
    }
}

/// Tell the side of `thread` across from `side`, which resolved or
/// reopened it as `by`, unless it heard nothing of it yet. A withdrawal
/// takes back that side's unread alerts instead, and tells it only when
/// it read one already.
fn tell_resolution(
    tx: &Write<'_>,
    outside: &dyn Records,
    thread: &Thread,
    side: Side,
    by: &str,
) -> Result<Delivered> {
    let mut delivered = Delivered::default();
    let Some(party) = Party::of(thread, side.other()) else {
        return Ok(delivered);
    };
    if !thread.posts.iter().any(Post::speaks) {
        return Ok(delivered);
    }
    let withdrawn = matches!(
        thread
            .resolution
            .as_ref()
            .map(|resolution| resolution.outcome.kind()),
        Some(OutcomeKind::Withdrawn)
    );
    if withdrawn && delivery::retract(tx, thread, &party)? {
        return Ok(delivered);
    }
    let texts = Texts::resolved(thread, by);
    delivery::deliver(tx, outside, thread, None, &party, texts, &mut delivered)?;
    Ok(delivered)
}
