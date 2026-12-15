//! Who takes part in a thread and what each may do.
use crate::{Coordination, daemon::Daemon};
use anyhow::{Result, ensure};
use shoal_daemon_base::callers::reach::Question;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    space_names::SpaceSelector,
    threads::{Holder, Side, Thread, ThreadNumber, ThreadSpace},
};

use super::records;
use crate::{
    item_numbers::{ItemKind, ItemNumber},
    scope::{Caller, Requester},
};

impl Coordination {
    /// The kind of the thread or approval request `number`, which `caller`
    /// reads; none when it is neither, or one the caller does not read.
    pub async fn readable_item_kind(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        number: ItemNumber,
    ) -> Result<Option<ItemKind>> {
        let held = (self.store)
            .read_log(move |read| crate::item_numbers::held_kind(read, number))
            .await?;
        let readable = match held {
            Some(ItemKind::Thread) => {
                let thread = (self.store)
                    .read_log(move |read| records::known(read, number))
                    .await?;
                self.reads(daemon, caller, &thread).await?
            }
            Some(ItemKind::Approval) => {
                let request = self.show_approval(number).await?;
                (self.reaches(daemon, caller, &request.space_id, Question::Read)).await?
            }
            None => false,
        };
        Ok(held.filter(|_| readable))
    }

    /// The full number `number` names for `caller`: a bare number names a
    /// thread of the caller's own space, which the user has none of.
    pub(crate) async fn thread_number(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        number: ThreadNumber,
    ) -> Result<ItemNumber> {
        // Space 0, the root, numbers no threads of its own.
        let own = match number {
            ThreadNumber::Own(_) => daemon
                .spaces()
                .find_space(&caller.space_id)
                .await?
                .map(|space| space.number),
            ThreadNumber::Full(_) => None,
        };
        number.resolve(own)
    }

    /// The thread `number` names for `caller`, which it must be able to
    /// read.
    pub async fn readable_thread(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        number: ThreadNumber,
    ) -> Result<Thread> {
        let number = self.thread_number(daemon, caller, number).await?;
        let thread = self
            .store
            .read_log(move |read| records::known(read, number))
            .await?;
        if !self.reads(daemon, caller, &thread).await? {
            return Err(self.unread_thread(daemon, caller, &thread).await?);
        }
        Ok(thread)
    }

    /// The refusal of `thread` to `caller`, which does not read it: one
    /// its command may ask to read the space the thread is numbered in,
    /// unless it is a pending review's comment, which only its writer's
    /// side reads.
    pub(super) async fn unread_thread(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        thread: &Thread,
    ) -> Result<anyhow::Error> {
        let message = format!(
            "thread {} is not yours to read: a space reads the threads that a space it reads took part in",
            thread.number.thread()
        );
        if thread.held {
            return Ok(anyhow::Error::msg(message));
        }
        self.outside_scope(daemon, caller, &thread.space_id, message, Question::Read)
            .await
    }

    /// Whether `caller` reads `thread`: those that a space it reads took
    /// part in, except a pending review's comment, which only its writer's
    /// side reads.
    pub(super) async fn reads(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        thread: &Thread,
    ) -> Result<bool> {
        if thread.held {
            return self.reads_held(daemon, caller, thread).await;
        }
        self.reaches_party(daemon, caller, thread, Question::Read)
            .await
    }

    /// Whether `caller` answers yes to `question` for a space that took
    /// part in `thread`, as the space it is numbered in, its opener or
    /// holder, now or earlier, a participant that linked it, or a space
    /// that numbers it still.
    async fn reaches_party(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        thread: &Thread,
        question: Question,
    ) -> Result<bool> {
        let state = self.store.state();
        let mut parties = records::earlier_parties(&state, thread.id);
        parties.push(thread.space_id.clone());
        parties.extend(thread.opener_id().cloned());
        parties.extend(records::linkers(&state, thread.id));
        parties.extend((thread.numbers.iter()).map(|party| party.space_id.clone()));
        for party in &parties {
            if self.reaches(daemon, caller, party, question).await? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Whether `caller` reads a thread a post of which sent the attached
    /// file `file`, whose copy it then reads too, in whichever space it is
    /// kept.
    pub async fn reads_posted_file(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        file: i64,
    ) -> Result<bool> {
        let threads = (self.store)
            .read_log(move |read| records::posting_file(read, file))
            .await?;
        for thread in &threads {
            if self.reads(daemon, caller, thread).await? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Whether `caller` reads `thread` as far as its posts are held: any
    /// thread that holds none, and a pending review's comment for the user
    /// and for a space that reaches the space that writes it.
    pub async fn reads_held(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        thread: &Thread,
    ) -> Result<bool> {
        match (thread.held, thread.opener_id()) {
            (false, _) => Ok(true),
            (true, Some(writer)) => {
                self.reaches(daemon, caller, writer, Question::Control)
                    .await
            }
            // The user or Shoal writes it, whose comments the user alone
            // reads.
            (true, None) => Ok(caller.controls_every_space()),
        }
    }

    /// The side of `thread` whose current party `caller` acts for: the
    /// opener's for the space that opened it, the holder's for the space
    /// that holds it or a space above that one, and for the user the
    /// opener's side of a thread the user opened and else the holder's;
    /// none for any other space. A holder takes no side of a thread that
    /// holds its posts, which it has not heard of yet.
    async fn current_side(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        thread: &Thread,
    ) -> Result<Option<Side>> {
        if thread.opened_by(&caller.space_id) {
            return Ok(Some(Side::Opener));
        }
        let reaches_holder = match &thread.holder {
            Holder::Space(holder) => {
                self.reaches(daemon, caller, &holder.id, Question::Control)
                    .await?
            }
            Holder::User => false,
        };
        if holds(caller, thread) || reaches_holder {
            ensure_reached(thread)?;
            return Ok(Some(Side::Holder));
        }
        Ok(None)
    }

    /// The side `caller` posts on in `thread`, which it reads: its own
    /// side as the current opener or holder; else the opener's for an
    /// earlier opener, the holder's for a space above the holder, the user
    /// acting for it, or an earlier holder; else none, as a participant,
    /// which controls a space that took part. Nobody but the opener's side
    /// posts in a thread that holds its posts.
    pub(super) async fn posting_side(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        thread: &Thread,
    ) -> Result<Option<Side>> {
        let current = self.current_side(daemon, caller, thread).await?;
        if current == Some(Side::Opener) || holds(caller, thread) {
            return Ok(current);
        }
        let space = caller.space_id.clone().unless_root();
        let earlier = records::earlier_side(&self.store.state(), thread.id, space.as_ref());
        let side = match (earlier, current) {
            (Some(Side::Opener), _) => earlier,
            (_, Some(_)) => current,
            (earlier, None) => earlier,
        };
        if side != Some(Side::Opener) {
            ensure_reached(thread)?;
        }
        if side.is_none() {
            self.ensure_participates(daemon, caller, thread).await?;
        }
        Ok(side)
    }

    /// Refuse `caller` a participant's post in `thread`, which it reads,
    /// unless it controls a space that took part in it: a space posts only
    /// in the threads it, or a space below it, takes part in.
    async fn ensure_participates(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        thread: &Thread,
    ) -> Result<()> {
        ensure!(
            (self.reaches_party(daemon, caller, thread, Question::Control)).await?,
            "you read thread {} but take no part in it: a space posts in the threads it or a space \
             below it took part in",
            thread.number.thread()
        );
        Ok(())
    }

    /// The side of `thread` whose current party `caller` acts for, which
    /// forwards that side's role and resolves; refused for any other
    /// caller, as one that may not control the holder, which names who
    /// coordinates it.
    pub(super) async fn acting_side(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        thread: &Thread,
    ) -> Result<Side> {
        if let Some(side) = self.current_side(daemon, caller, thread).await? {
            return Ok(side);
        }
        let message = format!(
            "thread {} is between {} and {}; only they forward or resolve it",
            thread.number.thread(),
            thread.party(Side::Opener),
            thread.party(Side::Holder)
        );
        Err(match &thread.holder {
            Holder::Space(holder) => {
                (self.outside_scope(daemon, caller, &holder.id, message, Question::Control)).await?
            }
            Holder::User => anyhow::Error::msg(message),
        })
    }

    /// The space `caller` speaks as: one of this machine's, or one the hub
    /// lists on another machine, as a coordinator there replying to a
    /// thread of a space here.
    pub(super) async fn speaker(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
    ) -> Result<ThreadSpace> {
        let selector = SpaceSelector::id(&caller.space_id);
        Ok(ThreadSpace::located(
            daemon.spaces().space_anywhere(&selector).await?,
        ))
    }

    /// The space `id`, here or on another machine, by the number and name
    /// it has there, or by its ID alone while the hub cannot be asked.
    pub(super) async fn named_space(&self, daemon: &dyn Daemon, id: SpaceId) -> ThreadSpace {
        match daemon
            .spaces()
            .space_anywhere(&SpaceSelector::id(&id))
            .await
        {
            Ok(located) => ThreadSpace::located(located),
            Err(error) => {
                crate::log!("space {id} is named by its ID: {error:#}");
                ThreadSpace::here(id)
            }
        }
    }

    /// Refuse `caller` resolving `thread` unless it is the opener's, or for
    /// a thread Shoal opened the holder's; the user resolves any thread.
    pub(super) async fn ensure_resolves(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        thread: &Thread,
    ) -> Result<Side> {
        let side = self.acting_side(daemon, caller, thread).await?;
        let resolver = match super::findings::is_finding(thread) {
            true => Side::Holder,
            false => Side::Opener,
        };
        ensure!(
            caller.resolves_any_thread() || side == resolver,
            "{} resolves thread {}",
            thread.party(resolver),
            thread.number.thread()
        );
        Ok(side)
    }
}

/// Whether `caller`'s space is the holder of `thread` itself, rather than
/// a space above it.
fn holds(caller: &Caller, thread: &Thread) -> bool {
    thread.holder.is(&caller.space_id)
}

/// Refuse the holder's side of `thread` while it holds its posts, as a
/// pending review's comment does until the review is submitted.
fn ensure_reached(thread: &Thread) -> Result<()> {
    ensure!(
        !thread.held,
        "thread {} is a comment of a pending review, which reaches its holder once the review \
         is submitted",
        thread.number.thread()
    );
    Ok(())
}

#[cfg(test)]
mod tests;
