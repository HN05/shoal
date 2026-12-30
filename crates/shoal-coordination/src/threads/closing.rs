use crate::daemon::Records;
use crate::follow_ups::FollowUps;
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
    let mut follow_ups = delivery::changed();
    for thread in &open {
        close_one(tx, outside, thread, (space_id, cause), &mut follow_ups)?;
    }
    Ok((
        open.iter().map(|thread| thread.number).collect(),
        follow_ups,
    ))
}

/// Closed by `space_id`'s end, which its opener hears of unless it ended.
fn close_one(
    tx: &Write<'_>,
    outside: &dyn Records,
    thread: &Thread,
    (space_id, cause): (&SpaceId, CloseCause),
    follow_ups: &mut FollowUps,
) -> Result<()> {
    let resolution = Resolution {
        outcome: Outcome::Closed { cause },
        by: Sender::Shoal,
        by_space: Some(space_id.clone()),
        resolved_at: crate::time::UnixTime::now(),
    };
    records::set_resolution(tx, thread.id, Some(&resolution))?;
    let opener = Party::of(thread, Side::Opener);
    if opener.is_none() || opener == Some(Party::Space(space_id.clone())) {
        return Ok(());
    }
    let label = party_label(&tx.read(), thread, space_id)?;
    let text = match cause {
        CloseCause::Completion => {
            format!("{label} finished its work, which closed the thread.")
        }
        CloseCause::Removal => format!("{label} was removed, which closed the thread."),
    };
    tell_opener(tx, outside, thread, text, follow_ups)
}

fn party_label(tx: &Read<'_>, thread: &Thread, space_id: &SpaceId) -> Result<String> {
    if let Some(label) = records::named(tx, space_id)? {
        return Ok(label);
    }
    let named = (thread.holder.space().into_iter())
        .chain(&thread.opener_space)
        .find(|space| space.id == *space_id);
    Ok(named.map_or_else(|| space_id.to_string(), ThreadSpace::label))
}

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

pub fn reopen(
    tx: &Write<'_>,
    outside: &dyn Records,
    space_id: &SpaceId,
    cause: CloseCause,
) -> Result<(Vec<ItemNumber>, FollowUps)> {
    reopen_where(tx, outside, (space_id, cause), |_| true, &HashSet::new())
}

/// As [`reopen`] for `space_id` arriving in a package. Its own threads
/// arrived as their source left them, so of those it reopens only the ones
/// its own closing closed. A party removed on another machine is `gone` too.
pub fn reopen_on_arrival(
    tx: &Write<'_>,
    outside: &dyn Records,
    (space_id, cause): (&SpaceId, CloseCause),
    gone: &HashSet<SpaceId>,
) -> Result<(Vec<ItemNumber>, FollowUps)> {
    let eligible = |thread: &Thread| {
        let closer = (thread.resolution.as_ref()).and_then(|r| r.by_space.as_ref());
        thread.space_id != *space_id || closer == Some(space_id)
    };
    reopen_where(tx, outside, (space_id, cause), eligible, gone)
}

fn reopen_where(
    tx: &Write<'_>,
    outside: &dyn Records,
    (space_id, cause): (&SpaceId, CloseCause),
    eligible: impl Fn(&Thread) -> bool,
    gone_elsewhere: &HashSet<SpaceId>,
) -> Result<(Vec<ItemNumber>, FollowUps)> {
    let read = tx.read();
    let closed =
        stored::all(read.state()).filter(|thread| thread.outcome() == Some(OutcomeKind::Closed));
    let closed: Vec<Thread> = (records::query(&read, closed)?.into_iter())
        .filter(|thread| records::is_numbered(thread) && eligible(thread))
        .collect();
    let state = tx.state();
    let mut gone = gone_parties(&state, &closed);
    gone.extend(gone_elsewhere.iter().cloned());
    let closed: Vec<Thread> = (closed.into_iter())
        .filter(|thread| reopens(thread, space_id, cause, &gone))
        .collect();
    let mut follow_ups = delivery::changed();
    for thread in &closed {
        reopen_one(tx, outside, thread, space_id, &mut follow_ups)?;
    }
    Ok((
        closed.iter().map(|thread| thread.number).collect(),
        follow_ups,
    ))
}

/// Without the posts Shoal made since its closing, and its opener hears of
/// it if it heard of the closing.
fn reopen_one(
    tx: &Write<'_>,
    outside: &dyn Records,
    thread: &Thread,
    space_id: &SpaceId,
    follow_ups: &mut FollowUps,
) -> Result<()> {
    let closed_at = (thread.resolution.as_ref()).map(|resolution| resolution.resolved_at);
    let told = records::drop_shoal_posts_since(tx, thread.id, closed_at)?;
    records::set_resolution(tx, thread.id, None)?;
    if told == 0 {
        return Ok(());
    }
    let Some(opener) = Party::of(thread, Side::Opener) else {
        return Ok(());
    };
    let reopened = records::reread(tx, thread.id)?;
    let label = party_label(&tx.read(), thread, space_id)?;
    let texts = Texts::resolved(&reopened, &label, &opener);
    delivery::deliver(tx, outside, &reopened, None, &opener, texts, follow_ups)?;
    Ok(())
}

/// Brings the threads numbered in `space` that `party` takes part in to
/// where its end leaves them: open while it has none, else closed for its
/// `end`. A thread something else resolved stays.
pub(super) fn follow_party(
    tx: &Write<'_>,
    outside: &dyn Records,
    (space, party): (&SpaceId, &SpaceId),
    end: Option<CloseCause>,
) -> Result<FollowUps> {
    let read = tx.read();
    let closed_by = |thread: &stored::StoredThread| {
        (thread.resolution.as_ref())
            .is_some_and(|resolution| resolution.resolver_id.as_ref() == Some(party))
    };
    let numbered_in = stored::all(read.state()).filter(|thread| {
        thread.space_id == *space && (thread.involves(party) || closed_by(thread))
    });
    let threads: Vec<Thread> = (records::query(&read, numbered_in)?.into_iter())
        .filter(records::is_numbered)
        .collect();
    let gone = gone_parties(&tx.state(), &threads);
    let mut follow_ups = delivery::changed();
    for thread in threads {
        let closed_for = match &thread.resolution {
            None => None,
            Some(resolution) => match resolution.outcome {
                Outcome::Closed { cause } if resolution.by_space.as_ref() == Some(party) => {
                    Some(cause)
                }
                _ => continue,
            },
        };
        if closed_for == end {
            continue;
        }
        let thread = match closed_for {
            Some(cause) if !reopens(&thread, party, cause, &gone) => continue,
            Some(_) => {
                reopen_one(tx, outside, &thread, party, &mut follow_ups)?;
                records::reread(tx, thread.id)?
            }
            None => thread,
        };
        if let Some(cause) = end {
            close_one(tx, outside, &thread, (party, cause), &mut follow_ups)?;
        }
    }
    Ok(follow_ups)
}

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

/// A restore retries only a removal's closure, so an undone completion that
/// waited for a removed opener would stay closed.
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

fn involved_spaces(thread: &Thread) -> impl Iterator<Item = &SpaceId> {
    let resolver = (thread.resolution.as_ref()).and_then(|resolution| resolution.by_space.as_ref());
    let holder = thread.holder.space().map(|holder| &holder.id);
    [resolver, holder, thread.opener_id(), Some(&thread.space_id)]
        .into_iter()
        .flatten()
}

/// A space on another machine has neither record here.
fn gone_parties(state: &State, threads: &[Thread]) -> HashSet<SpaceId> {
    let mut gone = HashSet::new();
    for party in threads.iter().flat_map(involved_spaces) {
        if !gone.contains(party) && removed(state, party) {
            gone.insert(party.clone());
        }
    }
    gone
}

fn removed(state: &State, id: &SpaceId) -> bool {
    shoal_store::removed_spaces::is_removed(state, id) && !shoal_store::spaces::exists(state, id)
}

#[cfg(test)]
mod tests;
