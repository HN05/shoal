//! Posting in a thread.
use std::path::Path;

use crate::{Coordination, daemon::Daemon};
use shoal_store::Write;

use anyhow::{Context as _, Result, ensure};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    code::NewCodeRef,
    edits::EditNumber,
    references::Mention,
    space_names::SpaceSelector,
    threads::{Answer, Holder, MAX_POST_LEN, NewPost, Post, Sender, Side, Thread, ThreadSpace},
};

use super::{
    ThreadTarget, delivery, ensure_open,
    rechecks::{self, Offer},
    records::{self, Author, NewRecord},
};
use crate::{
    alerts::send_with_files,
    code::{self, NewCode},
    daemon::Records,
    follow_ups::{FollowUp, FollowUps},
    model::Space,
    scope::{Caller, Requester as _},
};
use shoal_protocol::files::{FileSource, NewFile, SentFile};

/// Refuse a post's text that is empty or too long.
pub(super) fn validate_text(text: &str) -> Result<()> {
    ensure!(
        !text.trim().is_empty()
            && text.len() <= MAX_POST_LEN
            && !text.chars().any(|c| c.is_control() && c != '\n'),
        "a post is nonempty text without control characters other than newlines (max {MAX_POST_LEN} bytes)"
    );
    Ok(())
}

/// `post` as it is recorded from `side` of `thread`: its surface checked,
/// its images naming files of `attached`, and its answer resolved against
/// the latest surface the other side posted, with that action's label as
/// its text when it has none. A participant's post, on neither side,
/// offers no surface and answers none.
fn interacting(
    thread: &Thread,
    side: Option<Side>,
    mut post: NewPost,
    attached: &[&str],
) -> Result<NewPost> {
    let Some(side) = side else {
        ensure!(
            post.ui.is_none() && post.answer.is_none(),
            "you post in thread {} as a participant, on neither side, which offers no surface \
             and answers none",
            thread.number.thread()
        );
        return Ok(post);
    };
    post.ui = (post.ui).map(|ui| ui.checked(attached)).transpose()?;
    if let Some(answer) = post.answer.take() {
        let (answer, label) = answered(thread, side, answer)?;
        if post.text.trim().is_empty() {
            post.text = answer_text(&label, &answer.action);
        }
        post.answer = Some(answer);
    }
    Ok(post)
}

/// The text an answer without its own takes: the action's label, or its
/// id where the label is blank, cut to what a post holds.
fn answer_text(label: &str, action: &str) -> String {
    let text = [label, action]
        .into_iter()
        .find(|text| !text.trim().is_empty())
        .unwrap_or("Answered");
    if text.len() <= MAX_POST_LEN {
        return text.to_owned();
    }
    let mut end = MAX_POST_LEN - '…'.len_utf8();
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &text[..end])
}

/// `answer` from `side` of `thread` as it is recorded: on the latest
/// surface the other side posted, the only one that takes actions, with
/// the action's whole context; and the action's label.
fn answered(thread: &Thread, side: Side, answer: Answer) -> Result<(Answer, String)> {
    let offer = current_offer(thread, side, answer.post)?;
    let surface = (offer.post.ui.as_ref()).context("the offer has a surface")?;
    let values = surface.resolve(&answer.action, answer.values)?;
    let label = (surface.action(&answer.action)).map_or_else(String::new, |action| action.label);
    let answer = Answer {
        post: Some(offer.id),
        action: answer.action,
        values,
    };
    Ok((answer, label))
}

/// The latest surface the side across from `side` posted in `thread`, the
/// only one that takes actions, refused unless it is the post `answered`
/// names, when it names one.
fn current_offer(thread: &Thread, side: Side, answered: Option<i64>) -> Result<&Post> {
    let other = thread.party(side.other());
    let offer = (thread.offer_to(side)).with_context(|| {
        format!(
            "thread {} has no surface from {other} to answer",
            thread.number.thread()
        )
    })?;
    if let Some(post) = answered
        && post != offer.id
    {
        return Err(replaced(thread, side, post, offer.id));
    }
    Ok(offer)
}

/// The refusal of an answer from `side` of `thread` to the post `answered`,
/// whose surface the post `latest` replaced.
fn replaced(thread: &Thread, side: Side, answered: i64, latest: i64) -> anyhow::Error {
    let named = |id: i64| {
        (thread.post_number(id)).map_or_else(|| id.to_string(), |number| format!("#{number}"))
    };
    anyhow::anyhow!(
        "post {} of thread {} is not the latest surface {} posted, which alone takes actions; \
         answer {}",
        named(answered),
        thread.number.thread(),
        thread.party(side.other()),
        named(latest)
    )
}

/// Who posts: the side it takes, none for a participant, who sends it, and
/// the space it posts from, none for the user or Shoal.
pub struct Poster {
    pub side: Option<Side>,
    pub sender: Sender,
    pub space: Option<ThreadSpace>,
    /// Who held the thread when the poster's side was checked.
    pub seen: Holder,
}

impl Poster {
    pub(super) fn author(&self) -> Author<'_> {
        Author {
            side: self.side,
            sender: self.sender,
            space: self.space.as_ref(),
        }
    }
}

/// What a post carries besides its text: copies of files, places in code,
/// the entities its text references, and edits, by their space and number.
#[derive(Clone, Copy, Default)]
pub struct Attached<'a> {
    pub(super) files: &'a [SentFile],
    pub(super) code: &'a [NewCode],
    pub(super) mentions: &'a [Mention],
    pub(super) edits: &'a [(SpaceId, u32)],
}

/// The opening post of a thread: who posts it, its text, and the places in
/// code and the entities it references.
pub(super) struct Opening {
    pub(super) poster: Poster,
    pub(super) text: String,
    pub(super) code: Vec<NewCode>,
    pub(super) mentions: Vec<Mention>,
}

impl Opening {
    /// Record the post in the thread `id`, in the transaction that records
    /// the thread, and deliver it; the thread as it is now, and what
    /// follows.
    pub(super) fn record(
        &self,
        tx: &Write<'_>,
        id: i64,
        outside: &dyn Records,
    ) -> Result<(Thread, FollowUps)> {
        let post = NewPost {
            text: self.text.clone(),
            ..NewPost::default()
        };
        let attached = Attached {
            code: &self.code,
            mentions: &self.mentions,
            ..Attached::default()
        };
        record_post(tx, id, &self.poster, &post, attached, false, outside)
    }
}

/// Record `post` with what it has `attached` from `poster` in the thread
/// `id`, which must still be open, and deliver it; the thread as it is
/// now, and what follows: the versions of the code it points at are kept,
/// and a post the reviewer answers wakes it. A post from the side of a space that opened the thread makes the
/// thread wait, which keeps that space, so a space a removal reserved
/// takes none. A participant's post links the thread for its space, which
/// hears the replies.
pub fn record_post(
    tx: &Write<'_>,
    id: i64,
    poster: &Poster,
    post: &NewPost,
    attached: Attached<'_>,
    in_chat: bool,
    outside: &dyn Records,
) -> Result<(Thread, FollowUps)> {
    let thread = records::reread(tx, id)?;
    ensure_open(&thread)?;
    if let (Some(side), Some(answer)) = (poster.side, &post.answer) {
        let answered = (answer.post).context("an answer names the post it answers")?;
        let offer = rechecks::offer(tx, id, side, answered)?;
        if let Offer::Replaced { latest } = offer {
            return Err(replaced(&thread, side, answered, latest));
        }
    }
    match poster.side {
        Some(Side::Holder) => records::ensure_held_by(&thread, &poster.seen)?,
        Some(Side::Opener) => {
            if let Some(opener) = records::opener_here(&tx.state(), &thread) {
                outside.spaces().require_taking_work(&tx.read(), opener)?;
            }
        }
        None => {
            if let Some(space) = &poster.space {
                records::link_here(tx, &space.id, id)?;
            }
        }
    }
    let recorded = records::insert_post(
        tx,
        &NewRecord {
            thread: id,
            author: poster.author(),
            post,
            files: attached.files,
            code: attached.code,
            mentions: attached.mentions,
            in_chat,
            forwards: None,
            invited: &[],
        },
    )?;
    crate::edits::records::point(tx, recorded, attached.edits)?;
    super::settling::answered(tx, &thread, poster, post, outside)?;
    let thread = records::reread(tx, id)?;
    records::ensure_fits(&thread)?;
    let mut follow_ups = delivery::changed();
    delivery::deliver_post(tx, outside, &thread, &mut follow_ups)?;
    for (repository, spaces) in code::versioned(attached.code) {
        follow_ups.add(FollowUp::KeepCodeVersions(repository, spaces));
    }
    Ok((records::reread(tx, id)?, follow_ups))
}

impl Coordination {
    /// Add `post` with copies of the files `attachments`, the places in
    /// code `code` and the edits `edits` to the thread `target` names from
    /// the side `caller` posts on, or the user's without a caller, its
    /// references resolving from the user's working directory `directory`,
    /// and deliver it.
    #[expect(
        clippy::too_many_arguments,
        reason = "what the post says, beside the daemon"
    )]
    pub async fn post_to_thread(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        target: impl Into<ThreadTarget>,
        post: NewPost,
        attachments: Vec<NewFile>,
        code: Vec<NewCodeRef>,
        edits: Vec<EditNumber>,
        directory: Option<&Path>,
    ) -> Result<Thread> {
        let target = target.into();
        shoal_protocol::files::check_sent(&attachments)?;
        let code = self.new_code(daemon, caller, code).await?;
        let edits = self.named_edits(daemon, caller, None, &edits).await?;
        let thread = self.readable_thread(daemon, caller, target.number).await?;
        // The post goes to this thread's key, so the check holds for it.
        target.check(&thread)?;
        let side = match super::settling::answers_for_reviewer(
            caller.agrees_for_reviewers(),
            &thread,
            &post,
        ) {
            true => Some(Side::Opener),
            false => self.posting_side(daemon, caller, &thread).await?,
        };
        let attached: Vec<&str> = (attachments.iter())
            .filter_map(|file| file.path.file_name()?.to_str())
            .collect();
        let post = interacting(&thread, side, post, &attached)?;
        validate_text(&post.text)?;
        let mentions = self.mentions(daemon, caller, directory, &post.text).await?;
        let poster = self.poster(daemon, caller, side, &thread.holder).await?;
        let files_space = self.files_space(daemon, &poster, &thread).await?;
        let text = post.text.clone();
        let (id, outside) = (thread.id, self.records.clone());
        let (thread, follow_ups) = send_with_files(
            daemon,
            &files_space,
            FileSource::Thread,
            &text,
            attachments,
            caller,
            |files| {
                self.store.write(move |tx| {
                    let attached = Attached {
                        files: &files,
                        code: &code,
                        mentions: &mentions,
                        edits: &edits,
                    };
                    record_post(tx, id, &poster, &post, attached, false, &*outside)
                })
            },
        )
        .await?;
        self.follow_up(daemon, follow_ups).await;
        Ok(thread)
    }

    /// The space whose attached files keep the files `poster` sends in
    /// `thread`: the poster's own, or for the user or a poster on another
    /// machine the first space here that takes part in the thread, the one
    /// it was opened in first.
    async fn files_space(
        &self,
        daemon: &dyn Daemon,
        poster: &Poster,
        thread: &Thread,
    ) -> Result<Space> {
        let parties = (thread.numbers.iter().map(|party| &party.space_id))
            .chain(thread.opener_id())
            .chain(thread.holder.space().map(|holder| &holder.id));
        let candidates = poster
            .space
            .iter()
            .map(|space| &space.id)
            .chain(std::iter::once(&thread.space_id))
            .chain(parties);
        for candidate in candidates {
            if let Some(space) = daemon.spaces().find_space(candidate).await? {
                return Ok(space);
            }
        }
        daemon
            .spaces()
            .space(&SpaceSelector::id(&thread.space_id))
            .await
    }

    /// Who posts for `caller` on `side`, none for a participant, checked
    /// while `seen` held the thread: its space, here or on another machine,
    /// or the user.
    pub(super) async fn poster(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        side: Option<Side>,
        seen: &Holder,
    ) -> Result<Poster> {
        let (sender, space) = match Sender::of_party(&caller.space_id) {
            Sender::User => (Sender::User, None),
            Sender::Space | Sender::Shoal => {
                (Sender::Space, Some(self.speaker(daemon, caller).await?))
            }
        };
        Ok(Poster {
            side,
            sender,
            space,
            seen: seen.clone(),
        })
    }
}

#[cfg(test)]
mod tests;
