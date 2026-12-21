use anyhow::Result;
use shoal_protocol::{
    chat_marks::ChatMarked,
    code::NewCodeRef,
    files::NewFile,
    item_numbers::ItemNumber,
    protocol::ThreadMethod,
    references::WrittenIn,
    space_names::SpaceSelector,
    threads::{
        Answer, Listing, NewPost, Post, ReactionName, Resolving, Thread, ThreadKind, ThreadNumber,
        ThreadOpening, ThreadState,
    },
};

use crate::connection::{Daemon, Prepared, await_reply, request};

/// Open a thread of `kind` with the space `to`, else with the caller's
/// coordinator or the user, acting as the space `from`, with `opening`,
/// written where `written_in` says. Without a kind it joins the caller's
/// pending review of `to`, else is a question.
pub fn open(
    opening: ThreadOpening,
    kind: Option<ThreadKind>,
    to: Option<SpaceSelector>,
    from: Option<SpaceSelector>,
    written_in: WrittenIn,
) -> Prepared<Box<Thread>> {
    Prepared::new(ThreadMethod::OpenThread {
        opening,
        kind,
        to,
        from,
        written_in,
    })
}

/// Post `post`, written where `written_in` says, in `thread`, refused where
/// `expected` names another thread's key than the one at that number.
#[expect(
    clippy::too_many_arguments,
    reason = "what the post says, beside the daemon"
)]
pub async fn post(
    daemon: &impl Daemon,
    thread: ThreadNumber,
    expected: Option<i64>,
    post: NewPost,
    attachments: Vec<NewFile>,
    code: Vec<NewCodeRef>,
    edits: Vec<shoal_protocol::edits::EditNumber>,
    from: Option<SpaceSelector>,
    written_in: WrittenIn,
) -> Result<Thread> {
    let method = ThreadMethod::Post {
        thread,
        post: Box::new(post),
        attachments,
        code,
        edits,
        expected,
        from,
        written_in,
    };
    Ok(*request::<Box<Thread>>(daemon, method).await?)
}

/// Replace the text of the post `post` of `thread`, which the caller, or
/// the space `from` it acts as, wrote.
pub async fn amend(
    daemon: &impl Daemon,
    thread: ThreadNumber,
    post: u32,
    text: String,
    from: Option<SpaceSelector>,
    written_in: WrittenIn,
) -> Result<Thread> {
    let method = ThreadMethod::AmendPost {
        thread,
        post,
        text,
        from,
        written_in,
    };
    Ok(*request::<Box<Thread>>(daemon, method).await?)
}

/// Add the reaction `reaction` of the caller, or of the space `from` it
/// acts as, to the post `post` of `thread`, or remove it.
pub async fn react(
    daemon: &impl Daemon,
    thread: ThreadNumber,
    post: u32,
    reaction: ReactionName,
    remove: bool,
    from: Option<SpaceSelector>,
) -> Result<Thread> {
    let method = ThreadMethod::ReactToPost {
        thread,
        post,
        reaction,
        remove,
        from,
    };
    Ok(*request::<Box<Thread>>(daemon, method).await?)
}

/// Answer a surface in the thread `thread`, acting as the space `from`,
/// with `answer`: an action of the other side's latest surface and the
/// values entered for its inputs. Its post's text is the action's label.
pub async fn answer(
    daemon: &impl Daemon,
    thread: ThreadNumber,
    answer: Answer,
    from: Option<SpaceSelector>,
) -> Result<Thread> {
    let answering = NewPost {
        answer: Some(answer),
        ..NewPost::default()
    };
    let (attachments, code, changes) = (Vec::new(), Vec::new(), Vec::new());
    post(
        daemon,
        thread,
        None,
        answering,
        attachments,
        code,
        changes,
        from,
        WrittenIn::PlainText,
    )
    .await
}

pub async fn post_in_chat(
    daemon: &impl Daemon,
    space: SpaceSelector,
    thread: ThreadNumber,
) -> Result<ChatMarked> {
    request(daemon, ThreadMethod::PostInChat { space, thread }).await
}

pub async fn replied_in_chat(
    daemon: &impl Daemon,
    space: SpaceSelector,
    prompt: Option<String>,
) -> Result<()> {
    request(daemon, ThreadMethod::RepliedInChat { space, prompt }).await
}

/// Forward the role in the thread `thread` of the space `from` acts as, its
/// opener's or holder's, to `to`, else to that party's coordinator or the
/// user, with `note`, written where `written_in` says; `from` stays linked
/// to it unless `unlink`.
pub async fn forward(
    daemon: &impl Daemon,
    thread: ThreadNumber,
    to: Option<SpaceSelector>,
    note: Option<String>,
    unlink: bool,
    from: Option<SpaceSelector>,
    written_in: WrittenIn,
) -> Result<Thread> {
    let method = ThreadMethod::ForwardThread {
        thread,
        to,
        note,
        unlink,
        from,
        written_in,
    };
    Ok(*request::<Box<Thread>>(daemon, method).await?)
}

/// Bring the spaces `spaces` names, space 0 for the user, into the thread
/// `thread` as participants, as the space `from` acts as, with `note`
/// saying why, written where `written_in` says.
pub async fn invite(
    daemon: &impl Daemon,
    thread: ThreadNumber,
    spaces: Vec<SpaceSelector>,
    note: Option<String>,
    from: Option<SpaceSelector>,
    written_in: WrittenIn,
) -> Result<Thread> {
    let method = ThreadMethod::InviteToThread {
        thread,
        spaces,
        note,
        from,
        written_in,
    };
    Ok(*request::<Box<Thread>>(daemon, method).await?)
}

/// Keep `thread` whatever its holders, as the caller's hold with
/// `reason`.
pub async fn hold(
    daemon: &impl Daemon,
    thread: ThreadNumber,
    reason: Option<String>,
) -> Result<Thread> {
    let method = ThreadMethod::HoldThread { thread, reason };
    Ok(*request::<Box<Thread>>(daemon, method).await?)
}

/// Release the caller's hold on `thread`: the thread as the release
/// leaves it.
pub async fn release(daemon: &impl Daemon, thread: ThreadNumber) -> Result<Thread> {
    let method = ThreadMethod::ReleaseThread { thread };
    Ok(*request::<Box<Thread>>(daemon, method).await?)
}

/// Resolve `thread` as `resolving` says, refused where `expected` names
/// another thread's key than the one at that number.
pub async fn resolve(
    daemon: &impl Daemon,
    thread: ThreadNumber,
    expected: Option<i64>,
    resolving: Resolving,
    from: Option<SpaceSelector>,
) -> Result<Thread> {
    let method = ThreadMethod::ResolveThread {
        thread,
        resolving,
        expected,
        from,
    };
    Ok(*request::<Box<Thread>>(daemon, method).await?)
}

pub async fn list(
    daemon: &impl Daemon,
    space: Option<SpaceSelector>,
    state: ThreadState,
) -> Result<Listing> {
    let method = ThreadMethod::ListThreads {
        space,
        state,
        for_user: false,
    };
    request(daemon, method).await
}

pub async fn for_user(daemon: &impl Daemon) -> Result<Listing> {
    let method = ThreadMethod::ListThreads {
        space: None,
        state: ThreadState::Open,
        for_user: true,
    };
    request(daemon, method).await
}

pub async fn show(daemon: &impl Daemon, thread: ThreadNumber) -> Result<Thread> {
    Ok(*request::<Box<Thread>>(daemon, ThreadMethod::ShowThread { thread }).await?)
}

/// The post whose surface the caller's answer in `thread` takes, as the
/// space `from` answers when the caller carries no token.
pub async fn answered_offer(
    daemon: &impl Daemon,
    thread: ThreadNumber,
    from: Option<SpaceSelector>,
) -> Result<Option<Post>> {
    let method = ThreadMethod::AnsweredOffer { thread, from };
    let offer = request::<Option<Box<Post>>>(daemon, method);
    Ok(offer.await?.map(|post| *post))
}

pub async fn link(
    daemon: &impl Daemon,
    space: SpaceSelector,
    thread: ItemNumber,
) -> Result<Thread> {
    let method = ThreadMethod::LinkThread { space, thread };
    Ok(*request::<Box<Thread>>(daemon, method).await?)
}

pub async fn unlink(
    daemon: &impl Daemon,
    space: SpaceSelector,
    thread: ItemNumber,
) -> Result<Thread> {
    let method = ThreadMethod::UnlinkThread { space, thread };
    Ok(*request::<Box<Thread>>(daemon, method).await?)
}

/// The thread `item` of `space` once the other side of the post `after`
/// posts or it is resolved, waiting across daemon restarts; `restarted`
/// says the daemon restarted before the wait began.
pub async fn await_post(
    daemon: &impl Daemon,
    space: &SpaceSelector,
    item: u32,
    after: i64,
    key: Option<i64>,
    restarted: bool,
) -> Result<Thread> {
    let method = || ThreadMethod::AwaitPost {
        space: space.clone(),
        item,
        after,
        key,
    };
    Ok(*Box::<Thread>::try_from(
        await_reply(daemon, method, restarted).await?,
    )?)
}

/// From now on the edits of `space`'s agent are for the thread `thread`,
/// or for none; the thread they are for.
pub async fn switch(
    daemon: &impl Daemon,
    space: SpaceSelector,
    thread: Option<ThreadNumber>,
) -> Result<Option<Thread>> {
    let switched: Option<Box<Thread>> =
        request(daemon, ThreadMethod::SwitchThread { space, thread }).await?;
    Ok(switched.map(|thread| *thread))
}

pub async fn current(daemon: &impl Daemon, space: SpaceSelector) -> Result<Option<Thread>> {
    let current: Option<Box<Thread>> =
        request(daemon, ThreadMethod::CurrentThread { space }).await?;
    Ok(current.map(|thread| *thread))
}

/// Put the edits `edits`, bare numbers of `space` or else the caller's
/// own, into the thread `thread`, out of any other.
pub async fn add_edits(
    daemon: &impl Daemon,
    thread: ThreadNumber,
    space: Option<SpaceSelector>,
    edits: Vec<shoal_protocol::edits::EditNumber>,
) -> Result<Vec<shoal_protocol::edits::Edit>> {
    let method = ThreadMethod::AddEdits {
        thread,
        space,
        edits,
    };
    request(daemon, method).await
}

pub async fn remove_edits(
    daemon: &impl Daemon,
    thread: ThreadNumber,
    space: Option<SpaceSelector>,
    edits: Vec<shoal_protocol::edits::EditNumber>,
) -> Result<Vec<shoal_protocol::edits::Edit>> {
    let method = ThreadMethod::RemoveEdits {
        thread,
        space,
        edits,
    };
    request(daemon, method).await
}
