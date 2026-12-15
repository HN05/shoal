//! Closing a space's threads when it finishes or goes, and reopening them
//! when that is undone.
use crate::daemon::Records;
use crate::follow_ups::FollowUps;
use crate::{Coordination, daemon::Daemon};
use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::threads::{
    CloseCause, NewPost, Outcome, OutcomeKind, Resolution, Sender, Side, Thread, ThreadSpace,
};
use shoal_store::{Read, State, Write};
use std::collections::HashSet;

use super::{
    delivery::{self, Party, Texts},
    records::{self, Author, NewRecord},
    stored,
};
use crate::item_numbers::ItemNumber;

/// Close the open threads the space `space_id` is numbered in, opened or
/// holds, for `cause`, telling their openers, but the space itself, that it
/// finished or went; their numbers and what follows.
pub fn close(
    tx: &Write<'_>,
    outside: &dyn Records,
    space_id: &SpaceId,
    cause: CloseCause,
) -> Result<(Vec<ItemNumber>, FollowUps)> {
    let read = tx.read();
    let involving =
        stored::all(read.state()).filter(|thread| thread.is_open() && thread.involves(space_id));
    let open: Vec<Thread> = (records::query(&read, involving)?.into_iter())
        .filter(records::is_numbered)
        .collect();
    let resolution = Resolution {
        outcome: Outcome::Closed { cause },
        by: Sender::Shoal,
        by_space: Some(space_id.clone()),
        resolved_at: crate::time::UnixTime::now(),
    };
    let mut follow_ups = delivery::changed();
    for thread in &open {
        records::set_resolution(tx, thread.id, Some(&resolution))?;
        let opener = Party::of(thread, Side::Opener);
        if opener.is_none() || opener == Some(Party::Space(space_id.clone())) {
            continue;
        }
        let label = party_label(&tx.read(), thread, space_id)?;
        let text = match cause {
            CloseCause::Completion => {
                format!("{label} finished its work, which closed the thread.")
            }
            CloseCause::Removal => format!("{label} was removed, which closed the thread."),
        };
        tell_opener(tx, outside, thread, text, &mut follow_ups)?;
    }
    Ok((
        open.iter().map(|thread| thread.number).collect(),
        follow_ups,
    ))
}

/// How Shoal's post about `thread` names the space `space_id` that closed
/// or reopened it: by its record here, else as the thread names it, as for
/// a space of another machine.
fn party_label(tx: &Read<'_>, thread: &Thread, space_id: &SpaceId) -> Result<String> {
    if let Some(label) = records::named(tx, space_id)? {
        return Ok(label);
    }
    let named = (thread.holder.space().into_iter())
        .chain(&thread.opener_space)
        .find(|space| space.id == *space_id);
    Ok(named.map_or_else(|| space_id.to_string(), ThreadSpace::label))
}

/// Record Shoal's post `text` on the holder's side of `thread` and
/// deliver it to the opener.
fn tell_opener(
    tx: &Write<'_>,
    outside: &dyn Records,
    thread: &Thread,
    text: String,
    follow_ups: &mut FollowUps,
) -> Result<()> {
    let post = NewPost {
        text,
        ..NewPost::default()
    };
    records::insert_post(
        tx,
        &NewRecord {
            thread: thread.id,
            author: Author {
                side: Some(Side::Holder),
                sender: Sender::Shoal,
                space: None,
            },
            post: &post,
            files: &[],
            code: &[],
            mentions: &[],
            in_chat: false,
            forwards: None,
            invited: &[],
        },
    )?;
    let thread = records::reread(tx, thread.id)?;
    delivery::deliver_post(tx, outside, &thread, follow_ups)
}

/// Reopen the threads closed for `cause` by the space `space_id`, without
/// Shoal's posts that told their openers, and tell those openers; their
/// numbers and what follows. A thread a removal closed reopens once
/// every space it involves is back: the space it was opened in, its
/// opener, its holder and the space whose removal closed it, whichever of
/// them `space_id` restores last.
pub fn reopen(
    tx: &Write<'_>,
    outside: &dyn Records,
    space_id: &SpaceId,
    cause: CloseCause,
) -> Result<(Vec<ItemNumber>, FollowUps)> {
    let read = tx.read();
    let closed =
        stored::all(read.state()).filter(|thread| thread.outcome() == Some(OutcomeKind::Closed));
    let closed: Vec<Thread> = (records::query(&read, closed)?.into_iter())
        .filter(records::is_numbered)
        .collect();
    let gone = gone_parties(&tx.state(), &closed);
    let closed: Vec<Thread> = (closed.into_iter())
        .filter(|thread| reopens(thread, space_id, cause, &gone))
        .collect();
    let mut follow_ups = delivery::changed();
    for thread in &closed {
        let closed_at = (thread.resolution.as_ref()).map(|resolution| resolution.resolved_at);
        let told = records::drop_shoal_posts_since(tx, thread.id, closed_at)?;
        records::set_resolution(tx, thread.id, None)?;
        if told == 0 {
            continue;
        }
        let Some(opener) = Party::of(thread, Side::Opener) else {
            continue;
        };
        let reopened = records::reread(tx, thread.id)?;
        let label = party_label(&tx.read(), thread, space_id)?;
        let texts = Texts::resolved(&reopened, &label, &opener);
        delivery::deliver(
            tx,
            outside,
            &reopened,
            None,
            &opener,
            texts,
            &mut follow_ups,
        )?;
    }
    Ok((
        closed.iter().map(|thread| thread.number).collect(),
        follow_ups,
    ))
}

impl Coordination {
    /// Reopen the threads closed for `cause` by the space `id`, as
    /// [`reopen`] does, telling their openers.
    pub async fn reopen_threads(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        cause: CloseCause,
    ) -> Result<()> {
        let id = id.clone();
        let outside = self.records.clone();
        let reopened = (self.store).write(move |tx| reopen(tx, &*outside, &id, cause));
        let (_, follow_ups) = reopened.await?;
        self.follow_up(daemon, follow_ups).await;
        Ok(())
    }
}

/// Whether the closed `thread` reopens as the space `space_id` comes back
/// from what closed it for `cause`: the space closed it, or a removal
/// closed it and the space is one it involves. It waits while a space it
/// awaits for `cause` is still `gone`.
fn reopens(
    thread: &Thread,
    space_id: &SpaceId,
    cause: CloseCause,
    gone: &HashSet<SpaceId>,
) -> bool {
    let Some(resolution) = &thread.resolution else {
        return false;
    };
    let awaited = awaited_spaces(thread, cause);
    let involved = resolution.by_space.as_ref() == Some(space_id)
        || (cause == CloseCause::Removal && awaited.contains(&space_id));
    let waits = awaited.iter().any(|party| gone.contains(*party));
    resolution.outcome == (Outcome::Closed { cause }) && involved && !waits
}

/// The spaces a reopen of `thread` for `cause` waits for. A restore
/// retries only a removal's closure, so an undone completion that waited
/// for a removed opener would stay closed: it waits only for the space
/// that closed the thread and its holder.
fn awaited_spaces(thread: &Thread, cause: CloseCause) -> Vec<&SpaceId> {
    match cause {
        CloseCause::Removal => involved_spaces(thread).collect(),
        CloseCause::Completion => {
            let resolver = (thread.resolution.as_ref()).and_then(|r| r.by_space.as_ref());
            let holder = thread.holder.space().map(|holder| &holder.id);
            [resolver, holder].into_iter().flatten().collect()
        }
    }
}

/// The spaces a closed `thread` involves: the space that closed it, its
/// holder, its opener and the space it was opened in.
fn involved_spaces(thread: &Thread) -> impl Iterator<Item = &SpaceId> {
    let resolver = (thread.resolution.as_ref()).and_then(|resolution| resolution.by_space.as_ref());
    let holder = thread.holder.space().map(|holder| &holder.id);
    [resolver, holder, thread.opener_id(), Some(&thread.space_id)]
        .into_iter()
        .flatten()
}

/// The spaces `threads` involve that were removed and not restored: each
/// has a removal record and no live record. A space on another machine
/// has neither here.
fn gone_parties(state: &State, threads: &[Thread]) -> HashSet<SpaceId> {
    let mut gone = HashSet::new();
    for party in threads.iter().flat_map(involved_spaces) {
        if !gone.contains(party) && removed(state, party) {
            gone.insert(party.clone());
        }
    }
    gone
}

/// Whether the space `id` was removed and not restored.
fn removed(state: &State, id: &SpaceId) -> bool {
    shoal_store::removed_spaces::is_removed(state, id) && !shoal_store::spaces::exists(state, id)
}

#[cfg(test)]
mod tests;
