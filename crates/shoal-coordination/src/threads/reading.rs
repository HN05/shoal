//! Reading threads: listing and showing them, waiting for a reply,
//! linking one to receive its new posts, and which threads wait.
use crate::{Coordination, daemon::Daemon};
use shoal_selectors::Selector;
use std::collections::HashSet;
use std::time::Duration;

use anyhow::{Context as _, Result, ensure};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    space_names::SpaceSelector,
    threads::{Listing, MAX_THREAD_BYTES, Post, Sender, Thread, ThreadNumber, ThreadState},
};
use shoal_store::Read;
use shoal_store::among::Among;

use super::records;
use super::stored::{self, StoredThread};
use crate::{item_numbers::ItemNumber, scope::Caller};

/// Bytes of threads one listing returns, leaving room for the response
/// around them.
const LISTING_BUDGET: usize = crate::protocol::MAX_FRAME - 1024;
/// Rechecks a waited-for thread when no post wakes the wait, so removal of
/// its space ends it.
const POLL_INTERVAL: Duration = Duration::from_secs(5);

/// The newest of `threads` that fit one protocol response, oldest first.
/// A thread larger than a post may make one, as rewriting its choices
/// into surfaces can, counts as that large, so it keeps no more threads out
/// than a full one would; the response takes pieces to carry it.
pub(super) fn newest_that_fit(mut threads: Vec<Thread>) -> Result<Listing> {
    let mut used = 0;
    let mut start = threads.len();
    for (index, thread) in threads.iter().enumerate().rev() {
        let size = serde_json::to_vec(thread)?.len().min(MAX_THREAD_BYTES);
        used += size + 1;
        if used > LISTING_BUDGET {
            break;
        }
        start = index;
    }
    let threads = threads.split_off(start);
    Ok(Listing {
        threads,
        omitted: start,
    })
}

impl Coordination {
    /// The threads the space `selector` names takes part in, else every
    /// thread, in `state`, only those whose turn is the user's with
    /// `for_user`, the newest that fit one response, with their code
    /// followed to where it is now; a pending review's comments only for
    /// `caller` on their writer's side.
    pub async fn threads(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        selector: Option<&SpaceSelector>,
        state: ThreadState,
        for_user: bool,
    ) -> Result<Listing> {
        let space = match selector {
            Some(selector) => Some(daemon.spaces().space(selector).await?.id),
            None => None,
        };
        let kept = move |thread: &StoredThread| match state {
            ThreadState::Open => thread.is_open(),
            ThreadState::Resolved => !thread.is_open(),
            ThreadState::All => true,
        };
        let threads = self
            .store
            .read_log(move |read| records::of_space(read, space.as_ref(), kept))
            .await?;
        self.listed(daemon, caller, threads, for_user).await
    }

    /// `threads`, oldest first, as a listing shows them to `caller`: those
    /// that wait for the user alone when `for_user`, without a pending
    /// review's comments it does not read, the newest that fit one
    /// response, with their code followed.
    pub async fn listed(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        threads: Vec<Thread>,
        for_user: bool,
    ) -> Result<Listing> {
        let mut listed = Vec::new();
        for thread in threads {
            if (!for_user || thread.waits_for_user())
                && self.reads_held(daemon, caller, &thread).await?
            {
                listed.push(thread);
            }
        }
        let threads = listed;
        // Only the threads the listing returns follow their code; one a
        // rename made longer may leave out an older thread more.
        let mut listing = newest_that_fit(threads)?;
        self.follow_code(daemon, &mut listing.threads).await;
        let omitted = listing.omitted;
        let mut followed = newest_that_fit(listing.threads)?;
        followed.omitted += omitted;
        Ok(followed)
    }

    /// The thread `number` names, for `caller` to read, with its code
    /// followed to where it is now.
    pub async fn thread(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        number: ThreadNumber,
    ) -> Result<Thread> {
        let mut thread = self.readable_thread(daemon, caller, number).await?;
        self.follow_code(daemon, std::slice::from_mut(&mut thread))
            .await;
        Ok(thread)
    }

    /// The post whose surface `caller`'s answer in the thread `number`
    /// takes; none for a participant, or while the other side posted no
    /// surface.
    pub async fn answered_offer(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        number: ThreadNumber,
    ) -> Result<Option<Post>> {
        let thread = self.readable_thread(daemon, caller, number).await?;
        let side = self.posting_side(daemon, caller, &thread).await?;
        Ok(side.and_then(|side| thread.offer_to(side)).cloned())
    }

    /// The thread whose record's ID is `id`, while it exists.
    pub async fn thread_by_id(&self, id: i64) -> Result<Option<Thread>> {
        (self.store)
            .read_log(move |read| records::by_id(read, id))
            .await
    }

    /// Every open thread with a post, oldest first, which subscription
    /// snapshots page and the hub lists. Neither follows code: both run
    /// on their own, a snapshot after each store change, where following
    /// would make a background pass over the worktrees.
    pub async fn open_threads(&self) -> Result<Vec<Thread>> {
        self.store.read_log(records::open_with_posts).await
    }

    /// The spaces a new post in the thread `id` reaches: its opener, its
    /// holder and the spaces that linked it.
    pub async fn recipients(&self, id: i64) -> Result<Vec<SpaceId>> {
        (self.store)
            .read(move |read| Ok(records::recipients(read.state(), id)))
            .await
    }

    /// How many threads the space `id` opened here wait for their holder.
    pub async fn waiting_here(&self, id: &SpaceId) -> Result<usize> {
        let id = id.clone();
        self.store.read(move |read| waiting_count(read, &id)).await
    }

    /// Deliver the new posts of the thread `number` to the space
    /// `selector` names, which `caller` reads, or to the user for space 0,
    /// or stop delivering them: the thread as the change leaves it.
    pub async fn link_thread(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        selector: &SpaceSelector,
        number: ItemNumber,
        linked: bool,
    ) -> Result<Thread> {
        let space = match super::inviting::names_user(selector) {
            true => SpaceId::root(),
            false => daemon.spaces().space(selector).await?.id,
        };
        let thread = (self.readable_thread(daemon, caller, ThreadNumber::Full(number))).await?;
        let id = thread.id;
        let (changed, thread) = self
            .store
            .write(move |tx| {
                let changed = records::set_link(tx, &space, id, linked)?;
                Ok((changed, records::reread(tx, id)?))
            })
            .await?;
        ensure!(
            changed,
            "thread {number} is {}linked already",
            if linked { "" } else { "not " },
            number = number.thread()
        );
        Ok(thread)
    }

    /// The thread `item` of the space `selector` names, which `caller`
    /// reads, once a post answers the post `after`, as
    /// [`Thread::replies_to`] counts them, or it is resolved. The space's
    /// ID finds it, since the hub may give the space another number
    /// meanwhile.
    pub async fn await_post(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        selector: &SpaceSelector,
        item: u32,
        after: i64,
    ) -> Result<Thread> {
        let space = daemon.spaces().space(selector).await?;
        let id = space.id.clone();
        let thread = self
            .store
            .read_log(move |read| records::by_item(read, &id, item))
            .await?
            .with_context(|| {
                format!(
                    "{} has no thread {}.{item}",
                    space.name,
                    Selector::from(space.number)
                )
            })?;
        if !self.reads(daemon, caller, &thread).await? {
            return Err(self.unread_thread(daemon, caller, &thread).await?);
        }
        self.await_reply(thread.id, after).await
    }

    /// The thread whose key is `key`, which `caller` reads, once a post
    /// answers the post `after`, or it is resolved, wherever a new opener
    /// numbered it since: a wait that names its thread's key, as one that
    /// reconnects after a restart does.
    pub async fn await_post_of(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        key: i64,
        after: i64,
    ) -> Result<Thread> {
        let thread = (self.store)
            .read_log(move |read| records::by_id(read, key))
            .await?
            .context("the thread is gone")?;
        if !self.reads(daemon, caller, &thread).await? {
            return Err(self.unread_thread(daemon, caller, &thread).await?);
        }
        self.await_reply(key, after).await
    }

    /// The thread whose key is `key` once a post answers the post `after`,
    /// or it is resolved. The key follows the thread wherever a new opener
    /// numbers it, and the number it leaves another thread may take.
    pub(crate) async fn await_reply(&self, key: i64, after: i64) -> Result<Thread> {
        // Subscribe before reading, so a post in between still wakes.
        let mut changed = self.signals.watch_threads();
        loop {
            let thread = (self.store)
                .read_log(move |read| records::by_id(read, key))
                .await?
                .context("the thread is gone")?;
            let answered = (thread.replies_to(after))
                .with_context(|| format!("thread {} has no post {after}", thread.number.thread()))?
                .next()
                .is_some();
            if answered || !thread.is_open() {
                return Ok(thread);
            }
            // A closed channel only disables its wake; the poll still rechecks.
            tokio::select! {
                Ok(()) = changed.changed() => {}
                () = tokio::time::sleep(POLL_INTERVAL) => {}
            }
        }
    }
}

/// How many threads the space `id` opened wait for their holder.
pub fn waiting_count(read: &Read<'_>, id: &SpaceId) -> Result<usize> {
    let opened = stored::find(read.state(), &stored::BY_OPENER, &records::space_key(id))
        .filter(|thread| thread.is_open());
    let opened = records::turns(read, opened)?;
    Ok(opened.iter().filter(|thread| thread.is_waiting()).count())
}

/// The spaces `among` covers that opened a thread that waits for its
/// holder.
pub fn waiting_openers(read: &Read<'_>, among: &Among) -> Result<HashSet<SpaceId>> {
    let opened = (among.ids().iter())
        .flat_map(|id| stored::find(read.state(), &stored::BY_OPENER, &records::space_key(id)))
        .filter(|thread| thread.is_open());
    let opened = records::turns(read, opened)?.into_iter();
    Ok(opened
        .filter(Thread::is_waiting)
        .filter_map(|thread| thread.opener_id().cloned())
        .collect())
}

/// The newest open thread numbered in the space `id` whose turn is the
/// user's.
pub fn newest_waiting_for_user(read: &Read<'_>, id: &SpaceId) -> Result<Option<Thread>> {
    let state = read.state();
    let numbered_here = stored::find(state, &stored::THREADS_BY_SPACE, &records::space_key(id))
        .filter(|thread| thread.is_open());
    let threads = records::turns(read, numbered_here)?;
    Ok(threads.into_iter().rev().find(Thread::waits_for_user))
}

/// Each space with a thread it opened that waits for a space that holds it,
/// with that holder.
pub fn waiting_on_spaces(read: &Read<'_>) -> Result<Vec<(SpaceId, SpaceId)>> {
    let opened = stored::all(read.state()).filter(|thread| {
        thread.opener == Sender::Space && !thread.holder_id.is_root() && thread.is_open()
    });
    let opened = records::turns(read, opened)?;
    Ok((opened.into_iter())
        .filter(Thread::is_waiting)
        .filter_map(|thread| {
            let holder = thread.holder.space()?.id.clone();
            Some((thread.opener_id()?.clone(), holder))
        })
        .collect())
}
