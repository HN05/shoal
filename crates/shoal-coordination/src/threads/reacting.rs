use anyhow::{Context as _, Result};
use shoal_protocol::threads::{Holder, ReactionName, Sender, Thread, ThreadNumber};

use super::delivery;
use super::records::{self, stored_party};
use super::stored::{self, StoredReaction};
use crate::scope::Caller;
use crate::{Coordination, daemon::Daemon};

impl Coordination {
    /// Add the reaction `reaction` of `caller`'s party to the post `post` of
    /// the thread, or remove it. A party gives each reaction to a post once,
    /// so adding a given reaction or removing an absent one changes nothing.
    pub async fn react_to_post(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        number: ThreadNumber,
        post: u32,
        reaction: ReactionName,
        remove: bool,
    ) -> Result<Thread> {
        let thread = self.readable_thread(daemon, caller, number).await?;
        self.posting_side(daemon, caller, &thread).await?;
        let selector = format!("{}/post{post}", thread.number.thread());
        let reacted = (thread.posts.iter())
            .find(|candidate| candidate.number == post)
            .with_context(|| format!("{selector} does not exist"))?
            .id;
        let by = match Sender::of_party(&caller.space_id) {
            Sender::User => Holder::User,
            Sender::Space | Sender::Shoal => Holder::Space(self.speaker(daemon, caller).await?),
        };
        let given = StoredReaction {
            reaction,
            by: stored_party(&by),
        };
        let (id, outside) = (thread.id, self.records.clone());
        let (thread, changed) = (self.store)
            .write(move |tx| {
                super::ensure_staying(tx, &*outside, id)?;
                let current = stored::post(&tx.state(), reacted)?.reactions;
                let changed = match with_reaction(&current, given, remove) {
                    None => false,
                    Some(reactions) => {
                        records::set_reactions(tx, reacted, reactions)?;
                        true
                    }
                };
                let thread = records::reread(tx, id)?;
                records::ensure_fits(&thread)?;
                Ok((thread, changed))
            })
            .await?;
        if changed {
            self.follow_up(daemon, delivery::changed()).await;
        }
        Ok(thread)
    }
}

/// The reactions after the party of `given` gives it, or takes it back
/// when `remove`, or None when they stay as they are. A party is the same
/// across renames, so parties compare by ID.
fn with_reaction(
    reactions: &[StoredReaction],
    given: StoredReaction,
    remove: bool,
) -> Option<Vec<StoredReaction>> {
    let same =
        |other: &StoredReaction| other.reaction == given.reaction && other.by.id == given.by.id;
    let present = reactions.iter().any(same);
    match (present, remove) {
        (false, false) => Some([reactions, &[given]].concat()),
        (true, true) => Some(
            reactions
                .iter()
                .filter(|other| !same(other))
                .cloned()
                .collect(),
        ),
        (true, false) | (false, true) => None,
    }
}

#[cfg(test)]
mod tests;
