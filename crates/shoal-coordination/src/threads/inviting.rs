//! Inviting parties into a thread as participants, without a role.
use std::path::Path;

use anyhow::{Context as _, Result, bail, ensure};
use shoal_daemon_base::callers::reach::Question;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    model::Located,
    references::Mention,
    space_names::SpaceSelector,
    threads::{Holder, NewPost, Thread, ThreadNumber, ThreadSpace},
};
use shoal_store::Write;

use super::{
    delivery::{self, Party, Texts},
    ensure_open,
    posting::{self, Poster},
    records::{self, NewRecord},
};
use crate::follow_ups::FollowUps;
use crate::{Coordination, daemon::Daemon, daemon::Records, scope::Caller};

/// An invite to record: who invites whom, with what note and the entities
/// it references.
struct Invite {
    poster: Poster,
    invited: Vec<Holder>,
    note: Option<String>,
    mentions: Vec<Mention>,
}

impl Invite {
    /// The post's text: the note, else one naming whom it invites.
    fn text(&self) -> String {
        match &self.note {
            Some(note) => note.clone(),
            None => {
                let names: Vec<String> = self.invited.iter().map(Holder::label).collect();
                format!("Invited {}.", names.join(", "))
            }
        }
    }

    /// Record the invite in the thread `id`, which must still be open, as a
    /// post that takes no turn, link the thread for each invited party,
    /// which numbers it, and tell each, then the others; the thread as it
    /// is now.
    fn record(
        &self,
        tx: &Write<'_>,
        id: i64,
        outside: &dyn Records,
    ) -> Result<(Thread, FollowUps)> {
        ensure_open(&records::reread(tx, id)?)?;
        for party in &self.invited {
            let space = party.space().map(|space| &space.id);
            records::link_here(tx, &SpaceId::or_root(space), id)?;
        }
        let post = NewPost {
            text: self.text(),
            ..NewPost::default()
        };
        records::insert_post(
            tx,
            &NewRecord {
                thread: id,
                author: self.poster.author(),
                post: &post,
                files: &[],
                code: &[],
                mentions: &self.mentions,
                in_chat: false,
                forwards: None,
                invited: &self.invited,
            },
        )?;
        let thread = records::reread(tx, id)?;
        records::ensure_fits(&thread)?;
        let invite = (thread.posts.last()).context("the invite was not recorded")?;
        let mut follow_ups = delivery::changed();
        let told: Vec<Party> = self.invited.iter().map(Party::of_holder).collect();
        for party in &told {
            let texts = Texts::invited(&thread, invite, self.note.as_deref(), party);
            delivery::deliver(
                tx,
                outside,
                &thread,
                Some(invite),
                party,
                texts,
                &mut follow_ups,
            )?;
        }
        delivery::deliver_post_beyond(tx, outside, &thread, told, &mut follow_ups)?;
        Ok((thread, follow_ups))
    }
}

impl Coordination {
    /// Bring the spaces `spaces` names, space 0 for the user, into the
    /// thread `number` as participants, with `note` as the post that names
    /// them, its references resolving from the user's working directory
    /// `directory`: each numbers the thread, is woken, and hears its posts from
    /// then on. `caller` must post in the thread and read each space.
    pub async fn invite_to_thread(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        number: ThreadNumber,
        spaces: &[SpaceSelector],
        note: Option<String>,
        directory: Option<&Path>,
    ) -> Result<Thread> {
        let thread = self.readable_thread(daemon, caller, number).await?;
        ensure_open(&thread)?;
        ensure!(
            !thread.held,
            "thread {} is a comment of a pending review, which takes participants once the \
             review is submitted",
            thread.number.thread()
        );
        if let Some(note) = &note {
            posting::validate_text(note).context("invalid note")?;
        }
        let mentions = match &note {
            Some(note) => self.mentions(daemon, caller, directory, note).await?,
            None => Vec::new(),
        };
        self.posting_side(daemon, caller, &thread).await?;
        let invited = self.invitees(daemon, caller, &thread, spaces).await?;
        let invite = Invite {
            poster: self.poster(daemon, caller, None, &thread.holder).await?,
            invited,
            note,
            mentions,
        };
        let (id, outside) = (thread.id, self.records.clone());
        let (thread, follow_ups) = (self.store)
            .write(move |tx| invite.record(tx, id, &*outside))
            .await?;
        self.follow_up(daemon, follow_ups).await;
        Ok(thread)
    }

    /// The parties `spaces` names for `caller` to invite into `thread`:
    /// the user for space 0, and else spaces of this machine the caller
    /// reads, none of which takes part in the thread yet.
    async fn invitees(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        thread: &Thread,
        spaces: &[SpaceSelector],
    ) -> Result<Vec<Holder>> {
        ensure!(!spaces.is_empty(), "name a space to invite");
        let linkers = records::linkers(&self.store.state(), thread.id);
        let mut invited: Vec<Holder> = Vec::new();
        for selector in spaces {
            let party = match names_user(selector) {
                true => Holder::User,
                false => Holder::Space(self.invited_space(daemon, caller, selector).await?),
            };
            let id = party.space().map(|space| space.id.clone());
            let id = SpaceId::or_root(id.as_ref());
            let takes_part =
                thread.holder.is(&id) || thread.opened_by(&id) || linkers.contains(&id);
            ensure!(
                !takes_part,
                "{} takes part in thread {} already",
                party.label(),
                thread.number.thread()
            );
            if !invited.contains(&party) {
                invited.push(party);
            }
        }
        Ok(invited)
    }

    /// The space `selector` names, which must be this machine's, since a
    /// thread links only its own machine's spaces, and one `caller` reads.
    async fn invited_space(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        selector: &SpaceSelector,
    ) -> Result<ThreadSpace> {
        let space = match daemon.spaces().space_anywhere(selector).await? {
            Located::Here(space) => ThreadSpace::of(&space),
            Located::Elsewhere { space, machine } => bail!(
                "{} runs on {}, and a thread takes participants of its own machine alone",
                space.space.name,
                machine.name
            ),
        };
        ensure!(
            self.reaches(daemon, caller, &space.id, Question::Read)
                .await?,
            "you do not read {}, so you cannot invite it",
            space.label()
        );
        Ok(space)
    }
}

/// Whether `selector` names space 0, which stands for the user.
pub(super) fn names_user(selector: &SpaceSelector) -> bool {
    match selector {
        SpaceSelector::Number(number) => number.get() == 0,
        SpaceSelector::Id(id) => id.is_root(),
        SpaceSelector::Previous | SpaceSelector::Current(_) => false,
    }
}

#[cfg(test)]
mod tests;
