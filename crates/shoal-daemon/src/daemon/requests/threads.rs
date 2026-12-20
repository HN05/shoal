//! The daemon's answers to [`ThreadMethod`] requests, who may send them, and
//! what each requires of the space it acts on.
use shoal_daemon_base::callers::reach::{Need, Reading};
use std::sync::Arc;

use anyhow::{Result, bail};

use super::super::{
    Manager,
    answer::Answer,
    scope::{Caller, Scoped},
    target_checks::{Checked, TargetCheck},
};
use super::acting::acting;
use crate::protocol::{Body, ThreadMethod};
use shoal_coordination::threads::ThreadTarget;
use shoal_daemon_base::readers;
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::threads::Thread;

/// `thread` as a body for `reader`, numbered as its space numbers it.
fn thread(manager: &Manager, reader: &Caller, thread: Thread) -> Body {
    Body::SpaceThread(Box::new(read_by(manager, reader, thread)))
}

/// `thread`, and the entities its posts reference, numbered as the space
/// of `reader` numbers them.
fn read_by(manager: &Manager, reader: &Caller, thread: Thread) -> Thread {
    let space = reader.space_id.clone().unless_root();
    let numbering = readers::reader_of(&manager.store.state(), space.as_ref());
    thread.read_by(space.as_ref()).mentions_read_by(&numbering)
}

pub(super) async fn handle(
    manager: &Arc<Manager>,
    method: ThreadMethod,
    caller: &Caller,
) -> Result<Answer> {
    let method = match reviewer_writes(manager, caller, method).await? {
        Routed::Review(written) => return Ok(Answer::Body(thread(manager, caller, *written))),
        Routed::Thread(method) => method,
    };
    Ok(Answer::Body(match method {
        ThreadMethod::AwaitPost {
            space,
            item,
            after,
            key,
        } => {
            let (manager, caller) = (manager.clone(), caller.clone());
            return Ok(Answer::wait(async move {
                let coordination = &manager.coordination;
                let awaited = match key {
                    Some(key) => {
                        coordination
                            .await_post_of(&*manager, &caller, key, after)
                            .await
                    }
                    None => {
                        let awaited =
                            coordination.await_post(&*manager, &caller, &space, item, after);
                        awaited.await
                    }
                };
                Ok(thread(&manager, &caller, awaited?))
            }));
        }
        ThreadMethod::OpenThread {
            opening,
            kind,
            to,
            from,
            written_in,
        } => {
            let acting = acting(manager, caller, from).await?;
            let opened = manager.coordination.open_thread(
                &**manager,
                &acting,
                opening,
                kind,
                to.as_ref(),
                &written_in,
            );
            thread(manager, &acting, opened.await?)
        }
        ThreadMethod::OpenComment { workspace, opening } => {
            let opened = manager
                .coordination
                .open_comment(&**manager, caller, &workspace, opening);
            opened
                .await?
                .map_or(Body::Ok, |opened| thread(manager, caller, opened))
        }
        ThreadMethod::CloseOpened { opener, cause } => {
            let closed = manager.spaces.close_opened(&**manager, &opener, cause);
            closed.await?;
            Body::Ok
        }
        ThreadMethod::ReopenOpened { opener, cause } => {
            let reopened = (manager.coordination).reopen_threads(&**manager, &opener, cause);
            reopened.await?;
            Body::Ok
        }
        ThreadMethod::Post {
            thread: number,
            post,
            attachments,
            code,
            edits,
            expected,
            from,
            written_in,
        } => {
            let acting = acting(manager, caller, from).await?;
            super::influences::record_post(manager, &acting, number).await?;
            let posted = manager.coordination.post_to_thread(
                &**manager,
                &acting,
                ThreadTarget { number, expected },
                *post,
                attachments,
                code,
                edits,
                &written_in,
            );
            thread(manager, &acting, posted.await?)
        }
        ThreadMethod::AmendPost {
            thread: number,
            post,
            text,
            from,
            written_in,
        } => {
            let acting = acting(manager, caller, from).await?;
            super::influences::record_post(manager, &acting, number).await?;
            let amended = (manager.coordination).amend_post(
                &**manager,
                &acting,
                number,
                post,
                text,
                &written_in,
            );
            thread(manager, &acting, amended.await?)
        }
        ThreadMethod::PostInChat {
            space,
            thread: number,
        } => {
            super::influences::record_post(manager, caller, number).await?;
            let marked = manager
                .spaces
                .mark_chat_post(&**manager, caller, &space, number);
            Body::ChatMarked(marked.await?)
        }
        ThreadMethod::RepliedInChat { space, prompt } => {
            let execution = caller.execution_id();
            manager
                .spaces
                .reply_in_chat(&**manager, &space, execution, prompt)
                .await?;
            Body::Ok
        }
        ThreadMethod::ForwardThread {
            thread: number,
            to,
            note,
            unlink,
            from,
            written_in,
        } => {
            let acting = acting(manager, caller, from).await?;
            let forwarded = manager.coordination.forward_thread(
                &**manager,
                &acting,
                number,
                to.as_ref(),
                note,
                unlink,
                &written_in,
            );
            thread(manager, &acting, forwarded.await?)
        }
        ThreadMethod::InviteToThread {
            thread: number,
            spaces,
            note,
            from,
            written_in,
        } => {
            let acting = acting(manager, caller, from).await?;
            super::influences::record_invite(manager, &acting, number, &spaces).await?;
            let invited = (manager.coordination).invite_to_thread(
                &**manager,
                &acting,
                number,
                &spaces,
                note,
                &written_in,
            );
            thread(manager, &acting, invited.await?)
        }
        ThreadMethod::ResolveThread {
            thread: number,
            resolving,
            expected,
            from,
        } => {
            let acting = acting(manager, caller, from).await?;
            let target = ThreadTarget { number, expected };
            let resolved = manager
                .coordination
                .resolve_thread(&**manager, &acting, target, resolving);
            thread(manager, &acting, resolved.await?)
        }
        ThreadMethod::ListThreads {
            space,
            state,
            for_user,
        } => {
            let threads = manager.shown_threads(space.as_ref(), state).await?;
            let listed = manager
                .coordination
                .listed(&**manager, caller, threads, for_user);
            let mut listing = listed.await?;
            listing.threads = (listing.threads.into_iter())
                .map(|listed| read_by(manager, caller, listed))
                .collect();
            Body::SpaceThreads(listing)
        }
        ThreadMethod::HoldThread {
            thread: number,
            reason,
        } => {
            let held = (manager.coordination).hold_thread(&**manager, caller, number, reason);
            thread(manager, caller, held.await?)
        }
        ThreadMethod::ReleaseThread { thread: number } => {
            let released = (manager.coordination).release_thread(&**manager, caller, number);
            thread(manager, caller, released.await?)
        }
        ThreadMethod::ShowThread { thread: number } => thread(
            manager,
            caller,
            manager
                .coordination
                .thread(&**manager, caller, number)
                .await?,
        ),
        ThreadMethod::AnsweredOffer {
            thread: number,
            from,
        } => {
            let acting = acting(manager, caller, from).await?;
            let offer = manager
                .coordination
                .answered_offer(&**manager, &acting, number);
            Body::ThreadOffer(offer.await?.map(Box::new))
        }
        ThreadMethod::SwitchThread {
            space,
            thread: number,
        } => {
            let switched = manager
                .coordination
                .switch_thread(&**manager, caller, &space, number)
                .await?;
            Body::CurrentThread(
                switched.map(|switched| Box::new(read_by(manager, caller, switched))),
            )
        }
        ThreadMethod::CurrentThread { space } => Body::CurrentThread(
            manager
                .coordination
                .current_thread(&**manager, caller, &space)
                .await?
                .map(|current| Box::new(read_by(manager, caller, current))),
        ),
        ThreadMethod::AddEdits {
            thread: number,
            space,
            edits,
        } => Body::Edits(
            manager
                .coordination
                .add_edits(&**manager, caller, number, space.as_ref(), &edits)
                .await?,
        ),
        ThreadMethod::RemoveEdits {
            thread: number,
            space,
            edits,
        } => {
            let removed = manager.coordination.remove_edits(
                &**manager,
                caller,
                number,
                space.as_ref(),
                &edits,
            );
            Body::Edits(removed.await?)
        }
        ThreadMethod::LinkThread {
            space,
            thread: number,
        } => thread(
            manager,
            caller,
            manager
                .coordination
                .link_thread(&**manager, caller, &space, number, true)
                .await?,
        ),
        ThreadMethod::UnlinkThread {
            space,
            thread: number,
        } => thread(
            manager,
            caller,
            manager
                .coordination
                .link_thread(&**manager, caller, &space, number, false)
                .await?,
        ),
    }))
}

impl Checked for ThreadMethod {
    fn target_check(&self) -> Option<TargetCheck> {
        match self {
            Self::PostInChat { .. }
            | Self::RepliedInChat { .. }
            | Self::ListThreads { .. }
            | Self::LinkThread { .. }
            | Self::UnlinkThread { .. }
            | Self::SwitchThread { .. }
            | Self::CurrentThread { .. }
            | Self::AddEdits { .. }
            | Self::RemoveEdits { .. }
            | Self::AwaitPost { .. }
            | Self::OpenComment { .. } => Some(TargetCheck::Space),
            Self::OpenThread { .. }
            | Self::Post { .. }
            | Self::AmendPost { .. }
            | Self::ForwardThread { .. }
            | Self::InviteToThread { .. }
            | Self::HoldThread { .. }
            | Self::ReleaseThread { .. }
            | Self::ResolveThread { .. }
            | Self::ShowThread { .. }
            | Self::AnsweredOffer { .. }
            | Self::CloseOpened { .. }
            | Self::ReopenOpened { .. } => None,
        }
    }
}

impl Scoped for ThreadMethod {
    /// A request naming a space acts within the caller's scope: a thread
    /// opened or forwarded with a space, here or on another machine, a
    /// listing, a link, the caller's own chat. One naming a thread, or a
    /// wait in one, checks the caller takes part in it, or reads it, as it
    /// is answered.
    async fn scope(
        &mut self,
        manager: &Manager,
        caller: &Caller,
    ) -> Result<Option<&mut SpaceSelector>> {
        // A scoped caller acts as its own space.
        if let ThreadMethod::OpenThread { from, .. }
        | ThreadMethod::Post { from, .. }
        | ThreadMethod::AmendPost { from, .. }
        | ThreadMethod::ForwardThread { from, .. }
        | ThreadMethod::InviteToThread { from, .. }
        | ThreadMethod::ResolveThread { from, .. }
        | ThreadMethod::AnsweredOffer { from, .. } = self
        {
            *from = None;
        }
        Ok(match self {
            // The thread stays on its own machine, whichever runs the space.
            ThreadMethod::OpenThread { to: Some(to), .. }
            | ThreadMethod::ForwardThread { to: Some(to), .. } => {
                *to = SpaceSelector::id(
                    &manager
                        .coordination
                        .reached_space(manager, caller, to, Need::Control)
                        .await?,
                );
                None
            }
            ThreadMethod::OpenThread { to: None, .. }
            | ThreadMethod::ForwardThread { to: None, .. } => None,
            ThreadMethod::OpenComment { workspace, .. } => Some(workspace),
            ThreadMethod::PostInChat { space, .. }
            | ThreadMethod::RepliedInChat { space, .. }
            | ThreadMethod::LinkThread { space, .. }
            | ThreadMethod::UnlinkThread { space, .. }
            | ThreadMethod::SwitchThread { space, .. }
            | ThreadMethod::CurrentThread { space } => Some(space),
            ThreadMethod::AddEdits { space, .. } | ThreadMethod::RemoveEdits { space, .. } => {
                Some(caller.own_by_default(space))
            }
            ThreadMethod::ListThreads { space, .. } => Some(caller.own_by_default(space)),
            // The spaces it invites need only be read, which inviting
            // checks.
            ThreadMethod::Post { .. }
            | ThreadMethod::AmendPost { .. }
            | ThreadMethod::InviteToThread { .. }
            | ThreadMethod::HoldThread { .. }
            | ThreadMethod::ReleaseThread { .. }
            | ThreadMethod::AwaitPost { .. }
            | ThreadMethod::ResolveThread { .. }
            | ThreadMethod::ShowThread { .. }
            | ThreadMethod::AnsweredOffer { .. } => None,
            // Only another machine's daemon sends them, as the user.
            ThreadMethod::CloseOpened { .. } | ThreadMethod::ReopenOpened { .. } => {
                bail!(
                    "only another machine's daemon closes and reopens the threads its space opened"
                )
            }
        })
    }

    fn need(&self) -> Need {
        match self {
            ThreadMethod::ListThreads { .. }
            | ThreadMethod::ShowThread { .. }
            | ThreadMethod::AnsweredOffer { .. } => Need::Read(Reading::Only),
            ThreadMethod::AwaitPost { .. } => Need::Read(Reading::Recording),
            ThreadMethod::CurrentThread { .. } => Need::ReadControlled(Reading::Only),
            ThreadMethod::OpenThread { .. }
            | ThreadMethod::OpenComment { .. }
            | ThreadMethod::CloseOpened { .. }
            | ThreadMethod::ReopenOpened { .. }
            | ThreadMethod::Post { .. }
            | ThreadMethod::AmendPost { .. }
            | ThreadMethod::PostInChat { .. }
            | ThreadMethod::RepliedInChat { .. }
            | ThreadMethod::ForwardThread { .. }
            | ThreadMethod::InviteToThread { .. }
            | ThreadMethod::HoldThread { .. }
            | ThreadMethod::ReleaseThread { .. }
            | ThreadMethod::ResolveThread { .. }
            | ThreadMethod::LinkThread { .. }
            | ThreadMethod::UnlinkThread { .. }
            | ThreadMethod::SwitchThread { .. }
            | ThreadMethod::AddEdits { .. }
            | ThreadMethod::RemoveEdits { .. } => Need::Control,
        }
    }
}

/// Where a thread request goes: to the review its caller writes as a
/// reviewer, which answers with the thread it wrote, or to threads.
enum Routed {
    Review(Box<Thread>),
    Thread(ThreadMethod),
}

/// A reviewer's writes of the review it is asked for: a thread without a
/// kind or space opens a finding, and a post of text alone in a finding of
/// the reviewed work resolved `fixed` reopens it. Its other requests, and
/// every request of a space that writes no review, go to threads.
async fn reviewer_writes(
    manager: &Arc<Manager>,
    caller: &Caller,
    method: ThreadMethod,
) -> Result<Routed> {
    if !writes_review(&method) || caller.space_id.is_root() {
        return Ok(Routed::Thread(method));
    }
    let Some(review) = manager.reviews.reviewing(&caller.space_id).await? else {
        return Ok(Routed::Thread(method));
    };
    let reviews = &manager.reviews;
    if let ThreadMethod::OpenThread { opening, .. } = method {
        let opened = reviews.open_finding(&**manager, review, opening);
        return Ok(Routed::Review(Box::new(opened.await?)));
    }
    let ThreadMethod::Post { thread, post, .. } = &method else {
        return Ok(Routed::Thread(method));
    };
    match (reviews.reopen_finding(&**manager, review, *thread, post)).await? {
        Some(reopened) => Ok(Routed::Review(Box::new(reopened))),
        None => Ok(Routed::Thread(method)),
    }
}

/// Whether `method` has the shape of a reviewer's write: a thread without a
/// kind or space, which opens a finding, or a post of text alone, which may
/// reopen one. A post that names the key of its thread means that thread,
/// whatever finding its number would name.
fn writes_review(method: &ThreadMethod) -> bool {
    let opens = matches!(
        method,
        ThreadMethod::OpenThread {
            kind: None,
            to: None,
            from: None,
            ..
        }
    );
    let posts = matches!(
        method,
        ThreadMethod::Post { attachments, code, edits, from: None, expected: None, .. }
            if attachments.is_empty() && code.is_empty() && edits.is_empty()
    );
    opens || posts
}

#[cfg(test)]
mod tests;
