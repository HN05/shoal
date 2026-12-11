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
    post_files, records,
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
    let moving = stored::all(read.state()).filter(|thread| {
        let ours = thread.space_id == *from || thread.holder_id == *from;
        let theirs = thread.space_id == *to || thread.holder_id == *to;
        thread.is_open() && ours && !theirs
    });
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
        let numbered_here = &before.space_id == from;
        if numbered_here {
            records::renumber(tx, before.id, to)?;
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
        let stays = if numbered_here {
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
    Ok((moved, follow_ups))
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
