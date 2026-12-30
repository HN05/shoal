use anyhow::{Context as _, Result, bail};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::references::WrittenIn;
use shoal_protocol::threads::{Post, Sender, Thread, ThreadNumber};

use super::{delivery, posting, records};
use crate::scope::Caller;
use crate::time::UnixTime;
use crate::{Coordination, daemon::Daemon};

impl Coordination {
    /// Replace the text of the post `post` of the thread, which `caller`
    /// wrote, with `text` and the entities it references where it was
    /// written. The other parties see the new text where they next read
    /// the thread, marked amended.
    pub async fn amend_post(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        number: ThreadNumber,
        post: u32,
        text: String,
        written_in: &WrittenIn,
    ) -> Result<Thread> {
        posting::validate_text(&text)?;
        let thread = self.readable_thread(daemon, caller, number).await?;
        let amended = amended_post(&thread, post, &caller.space_id)?.id;
        let mentions = self.mentions(daemon, caller, written_in, &text).await?;
        let (id, outside) = (thread.id, self.records.clone());
        let thread = (self.store)
            .write(move |tx| {
                super::ensure_staying(tx, &*outside, id)?;
                records::amend_text(tx, amended, &text, &mentions, UnixTime::now())?;
                let thread = records::reread(tx, id)?;
                records::ensure_fits(&thread)?;
                Ok(thread)
            })
            .await?;
        self.follow_up(daemon, delivery::changed()).await;
        Ok(thread)
    }
}

/// The post `number` of `thread`, which the party `writer`, space 0 for the
/// user, wrote. Shoal's posts and other parties' are refused.
fn amended_post<'a>(thread: &'a Thread, number: u32, writer: &SpaceId) -> Result<&'a Post> {
    let selector = format!("{}/post{number}", thread.number.thread());
    let post = (thread.posts.iter())
        .find(|post| post.number == number)
        .with_context(|| format!("{selector} does not exist"))?;
    if !wrote(post, writer) {
        bail!(
            "{selector} is {}'s, and only its writer amends a post",
            post.author()
        );
    }
    Ok(post)
}

/// Whether the party `writer`, space 0 for the user, wrote `post`. Shoal
/// writes the posts without a space or the user as sender.
fn wrote(post: &Post, writer: &SpaceId) -> bool {
    match (post.sender, &post.space) {
        (_, Some(space)) => space.id == *writer,
        (Sender::User, None) => writer.is_root(),
        (Sender::Shoal | Sender::Space, None) => false,
    }
}

#[cfg(test)]
mod tests;
