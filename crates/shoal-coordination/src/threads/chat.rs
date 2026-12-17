use crate::daemon::Records;
use crate::follow_ups::FollowUps;
use crate::{Coordination, daemon::Daemon};
use anyhow::{Result, ensure};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    item_numbers::ItemNumber,
    references::WrittenIn,
    threads::{Holder, NewPost, Post, Sender, Side, Thread, ThreadNumber, ThreadSpace},
};
use shoal_store::{State, Write};

use super::{
    delivery::{self, Party, Texts},
    ensure_open,
    posting::{Attached, Poster, record_post},
    records,
};
use crate::{model::Space, scope::Caller};

pub fn number_of(state: &State, id: i64) -> Result<ItemNumber> {
    records::number(state, id)
}

const REPLIED: &str = "The user replied in the chat.";

/// Some agents' hooks pass no message, so the post then points to the chat.
fn in_chat(message: Option<&str>) -> NewPost {
    NewPost {
        text: chat_text(message, crate::alerts::WROTE_IN_CHAT),
        ..NewPost::default()
    }
}

fn chat_text(message: Option<&str>, fallback: &str) -> String {
    let text: String = (message.unwrap_or_default().chars())
        .map(|c| if c.is_control() && c != '\n' { ' ' } else { c })
        .collect();
    match shoal_text::blank_lines_trimmed(&text) {
        "" => fallback.to_owned(),
        text => shoal_text::cut_bytes(text.to_owned(), shoal_protocol::threads::MAX_POST_LEN),
    }
}

fn side_of(thread: &Thread, id: &SpaceId) -> Option<Side> {
    match (thread.opener, &thread.holder) {
        _ if thread.opener_id() == Some(id) => Some(Side::Opener),
        (_, Holder::Space(holder)) if &holder.id == id => Some(Side::Holder),
        _ => None,
    }
}

fn answered_in_chat(tx: &Write<'_>, space_id: &SpaceId) -> Result<Vec<(Thread, Post)>> {
    let read = tx.read();
    let open = records::query(&read, records::open_with_chat_posts(read.state(), space_id))?;
    Ok(open
        .into_iter()
        .filter_map(|thread| {
            let last = thread.last_turn()?.clone();
            let ours = last.in_chat
                && last
                    .space
                    .as_ref()
                    .is_some_and(|space| &space.id == space_id);
            ours.then_some((thread, last))
        })
        .collect())
}

pub fn record_replies(
    tx: &Write<'_>,
    outside: &dyn Records,
    space_id: &SpaceId,
    prompt: Option<&str>,
) -> Result<FollowUps> {
    let text = chat_text(prompt, REPLIED);
    let answered = answered_in_chat(tx, space_id)?;
    let mut follow_ups = match answered.is_empty() {
        true => FollowUps::default(),
        false => delivery::changed(),
    };
    for (thread, post) in answered {
        let Some(side) = post.side.map(Side::other) else {
            continue;
        };
        let reply = NewPost {
            text: text.clone(),
            ..NewPost::default()
        };
        let reply_id = records::insert_post(
            tx,
            &records::NewRecord {
                thread: thread.id,
                author: records::Author {
                    side: Some(side),
                    sender: Sender::User,
                    space: None,
                },
                post: &reply,
                files: &[],
                code: &[],
                mentions: &[],
                in_chat: true,
                forwards: None,
                invited: &[],
            },
        )?;
        if records::ensure_fits(&records::reread(tx, thread.id)?).is_err() {
            records::replace_text(tx, reply_id, REPLIED)?;
        }
        let Some(party) = Party::of(&thread, side) else {
            continue;
        };
        let retracted = match post.alert {
            Some(alert) => shoal_daemon_base::alerts::retract_unread(tx, alert),
            None => false,
        };
        if !retracted && party != Party::User {
            let thread = records::reread(tx, thread.id)?;
            let text = format!(
                "The user replied in the chat to post {} of thread {} ({}); it needs no reply from you.",
                post.id,
                thread.number.thread(),
                thread.one_line()
            );
            delivery::deliver(
                tx,
                outside,
                &thread,
                None,
                &party,
                Texts::notice(text),
                &mut follow_ups,
            )?;
        }
    }
    Ok(follow_ups)
}

impl Coordination {
    pub async fn chat_post_thread(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        space: &Space,
        number: ThreadNumber,
    ) -> Result<Thread> {
        let thread = self.readable_thread(daemon, caller, number).await?;
        ensure!(
            side_of(&thread, &space.id).is_some(),
            "{} posts in its chat only in a thread it opened or holds; post in thread {} with shoal send",
            space.name,
            thread.number.thread()
        );
        ensure_open(&thread)?;
        Ok(thread)
    }

    pub async fn post_marked(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        space: &Space,
        id: i64,
        message: Option<String>,
    ) -> Result<()> {
        let post = in_chat(message.as_deref());
        let mentions = (self.mentions(daemon, caller, &WrittenIn::HERE, &post.text)).await?;
        let outside = self.records.clone();
        let space = space.clone();
        let follow_ups = self
            .store
            .write(move |tx| {
                let thread = records::reread(tx, id)?;
                // The thread may have gone to another holder since the turn
                // was marked, which leaves the space no side to post from.
                let Some(side) = side_of(&thread, &space.id) else {
                    crate::log!(
                        "post of {} in its chat dropped: it no longer takes part in thread {}",
                        space.name,
                        thread.number.thread()
                    );
                    return Ok(FollowUps::default());
                };
                let poster = Poster {
                    side: Some(side),
                    sender: Sender::Space,
                    space: Some(ThreadSpace::of(&space)),
                    seen: thread.holder.clone(),
                };
                let attached = Attached {
                    mentions: &mentions,
                    ..Attached::default()
                };
                let (_, follow_ups) =
                    record_post(tx, id, &poster, &post, attached, true, &*outside)?;
                Ok(follow_ups)
            })
            .await?;
        self.follow_up(daemon, follow_ups).await;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
