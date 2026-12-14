//! Handing a space's open threads to the space that absorbs its work.
use crate::daemon::Records;
use crate::follow_ups::FollowUps;
use crate::{Coordination, daemon::Daemon};
use shoal_store::Write;
use std::collections::HashMap;

use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::threads::{Side, Thread, ThreadSpace};

use super::{
    delivery::{self, Party, Texts},
    party_numbers, post_files, records,
    stored::{self, StoredPost},
};
use crate::item_numbers::ItemNumber;

/// Give the open threads of the space `from` to the space `to`, as the
/// module says, pointing the posts `from` sent at the copies of their
/// files, which `copies` maps each file's record ID to; the moved threads'
/// numbers, as they are now, and what follows telling their other side.
fn move_open(
    tx: &Write<'_>,
    outside: &dyn Records,
    from: &SpaceId,
    to: &SpaceId,
    copies: &HashMap<i64, i64>,
) -> Result<(Vec<ItemNumber>, FollowUps)> {
    let read = tx.read();
    let moving =
        stored::all(read.state()).filter(|thread| thread.is_open() && moves(thread, from, to));
    let open: Vec<Thread> = (records::query(&read, moving)?.into_iter())
        .filter(records::is_numbered)
        .collect();
    let (absorber, absorbed) = (
        records::label(&tx.read(), to)?,
        records::label(&tx.read(), from)?,
    );
    let mut moved = Vec::new();
    let mut follow_ups = delivery::changed();
    for before in open {
        if &before.space_id == from {
            records::renumber(tx, before.id, to)?;
        }
        // A forward may have given the opener's role to a space other than
        // the one the thread is numbered in.
        let opened_by_from = before.opener_id() == Some(from);
        if records::reread(tx, before.id)?.opener_id() == Some(from) {
            records::set_opener(tx, before.id, Some(&ThreadSpace::here(to.clone())))?;
        }
        if before
            .holder
            .space()
            .is_some_and(|holder| &holder.id == from)
        {
            records::set_holder(tx, before.id, Some(&ThreadSpace::here(to.clone())))?;
        }
        repoint_files(tx, before.id, from, to, copies)?;
        let after = records::reread(tx, before.id)?;
        // The side that stays hears where the thread went.
        let stays = if opened_by_from {
            Side::Holder
        } else {
            Side::Opener
        };
        if let Some(party) = Party::of(&after, stays)
            && after.posts.iter().any(|post| post.speaks())
        {
            let texts = Texts::notice(moved_text(&before, &after, &absorber, &absorbed));
            delivery::deliver(tx, outside, &after, None, &party, texts, &mut follow_ups)?;
        }
        moved.push(after.number);
    }
    join_threads_taken_part_in(tx, from, to, copies)?;
    Ok((moved, follow_ups))
}

/// Have `to` take part in each open thread `from` took part in: link the
/// ones `from` linked and number the ones `from` numbers, keeping any
/// number `to` gives them already, and point `from`'s posts there at the
/// copies of their files.
fn join_threads_taken_part_in(
    tx: &Write<'_>,
    from: &SpaceId,
    to: &SpaceId,
    copies: &HashMap<i64, i64>,
) -> Result<()> {
    let state = tx.state();
    let mut taken_part_in = party_numbers::threads_of(&state, from);
    taken_part_in.extend(
        stored::all(&state)
            .filter(|thread| stored::linkers(&state, thread.id).contains(from))
            .map(|thread| thread.id),
    );
    taken_part_in.sort_unstable();
    taken_part_in.dedup();
    let open = taken_part_in
        .into_iter()
        .filter(|id| stored::get(&state, *id).is_some_and(|thread| thread.is_open()));
    for id in open {
        if stored::linkers(&state, id).contains(from) {
            records::link_here(tx, to, id)?;
        } else {
            party_numbers::join(tx, id, to)?;
        }
        repoint_files(tx, id, from, to, copies)?;
    }
    Ok(())
}

/// The posts `from` sent in the thread `id` name the copies of their files,
/// and `to` as their sender.
fn repoint_files(
    tx: &Write<'_>,
    id: i64,
    from: &SpaceId,
    to: &SpaceId,
    copies: &HashMap<i64, i64>,
) -> Result<()> {
    let state = tx.state();
    let sent = (stored::posts(&state, id).into_iter())
        .filter(|post| post.sender_id.as_ref() == Some(from));
    for post in sent {
        let files: Vec<i64> = (post_files::ids(&state, post.id).iter())
            .filter_map(|file| copies.get(file).copied())
            .collect();
        post_files::set(tx, post.id, &files);
        let repointed = StoredPost {
            sender_id: Some(to.clone()),
            ..post.clone()
        };
        stored::put_post(tx, repointed);
    }
    Ok(())
}

/// What the side that stays is told of `before`, which is `after` now that
/// `absorber` took over the work of `absorbed`.
fn moved_text(before: &Thread, after: &Thread, absorber: &str, absorbed: &str) -> String {
    let mut text = format!("Thread {} ({})", before.number.thread(), before.one_line());
    if before.number != after.number {
        text.push_str(&format!(" is thread {} now", after.number.thread()));
    }
    if before.holder != after.holder {
        let joiner = if before.number == after.number {
            ""
        } else {
            ","
        };
        text.push_str(&format!("{joiner} held by {}", after.holder.label()));
    }
    text.push_str(&format!(": {absorber} took over the work of {absorbed}."));
    text
}

/// Whether the space `to` takes the thread `thread` over from the space
/// `from`: `from` has a role in it or numbers it there, and `to` does not
/// hold the role across from `from`'s, which one space cannot hold both of.
fn moves(thread: &stored::StoredThread, from: &SpaceId, to: &SpaceId) -> bool {
    let opener = thread.opener_id.as_ref();
    let holder = &thread.holder_id;
    let across = (opener == Some(from) && holder == to) || (holder == from && opener == Some(to));
    let ours = thread.space_id == *from || holder == from || opener == Some(from);
    ours && !across
}

impl Coordination {
    /// Give the open threads of the space `from` to the space `to`, as
    /// [`move_open`] does, and return their numbers as they are now.
    pub async fn move_open_threads(
        &self,
        daemon: &dyn Daemon,
        from: &SpaceId,
        to: &SpaceId,
        copies: HashMap<i64, i64>,
    ) -> Result<Vec<ItemNumber>> {
        let (from, to, outside) = (from.clone(), to.clone(), self.records.clone());
        let (moved, follow_ups) = (self.store)
            .write(move |tx| move_open(tx, &*outside, &from, &to, &copies))
            .await?;
        self.follow_up(daemon, follow_ups).await;
        Ok(moved)
    }
}

#[cfg(test)]
mod tests;
