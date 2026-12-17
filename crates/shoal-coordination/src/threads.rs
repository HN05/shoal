//! Threads: conversations between whoever opened one and whoever holds it
//! now, as `docs/design/coordination.md` describes them.
use crate::{
    Coordination,
    daemon::{Daemon, Records},
};
use anyhow::{Context as _, Result, bail, ensure};
use shoal_daemon_base::callers::reach::Question;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    hub::Member,
    model::Located,
    protocol::{Body, Operation, ThreadMethod},
    references::WrittenIn,
    reviews::{ReviewId, Severity},
    space_names::SpaceSelector,
    threads::{Finding, Holder, Side, Thread, ThreadKind, ThreadOpening, ThreadSpace},
};
use shoal_store::Write;

use crate::{alerts::Recipients, notifications::Source, scope::Caller};
use posting::Opening;
use records::{NewThread, Opener};

mod chat;
mod closing;
mod delivery;
pub mod findings;
mod forwarding;
mod holding;
pub(crate) mod holds;
mod inviting;
mod journal;
mod lifetime;
mod location;
mod moving;
mod outcomes;
mod parties;
pub(crate) mod party_numbers;
mod post_columns;
mod post_files;
pub mod posting;
mod reading;
pub(crate) mod rechecks;
mod records;

mod resolving;
pub(crate) mod settling;
mod stored;
mod target;
pub mod turns;
mod user_turns;

pub use chat::{number_of, record_replies as record_chat_replies};
pub use closing::{close, reopen};
pub use delivery::Elsewhere;
pub(crate) use holds::ThreadHoldKind;
pub(crate) use location::{LocatedThread, ThreadLocation};
pub(crate) use party_numbers::PartyNumberKind;
pub(crate) use post_files::PostFileKind;
pub use reading::{newest_waiting_for_user, waiting_count, waiting_on_spaces, waiting_openers};
#[cfg(any(test, feature = "test-support"))]
pub(crate) use records::delete as delete_threads;
#[cfg(test)]
pub(crate) use records::give_to_user;
pub use records::{
    forget_space, number_space, renumber_alert, shown, shown_ids, shown_parties, thread_space,
};
#[cfg(any(test, feature = "test-support"))]
pub(crate) use records::{give_to, numbers_of_space, seed, seed_post};
pub(crate) use stored::get as stored_thread;
pub use stored::of_review as findings_of_review;
pub(crate) use stored::{
    HolderKind, LinkKind, PostKind, ThreadStateKind, affected_by_post, affected_by_thread,
};
pub use target::ThreadTarget;
pub use user_turns::user_turn_interests;

impl Coordination {
    /// Open a thread of `kind` named `name` from `caller`, or from the
    /// user without one, with the space `to` names, else with the caller's
    /// coordinator or the user. Without a kind, it is a `review` thread of
    /// the opener's pending review of its holder, which holds its posts and
    /// which a severity towards a space below starts, else a question; a review of a workspace on another machine is kept
    /// there, which numbers its comments. An empty one notifies no one
    /// until its first post; one with a body or code gets its opening post
    /// at once, which carries the code and the references it makes where
    /// `written_in` says.
    pub async fn open_thread(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        opening: ThreadOpening,
        kind: Option<ThreadKind>,
        to: Option<&SpaceSelector>,
        written_in: &WrittenIn,
    ) -> Result<Thread> {
        validate(&opening)?;
        ensure!(
            kind != Some(ThreadKind::Review),
            "a review thread joins a pending review: open one towards a space below with --space \
             and --severity, which starts your review of it"
        );
        // Space 0, the root, numbers no threads of its own.
        let opened = match (caller.space_id.clone().unless_root(), to) {
            // Numbered in the space it is opened with, on that space's
            // machine, which takes a request for a space this one lacks.
            (None, Some(to)) => {
                let target = ThreadSpace::of(&daemon.spaces().space(to).await?);
                Opened::by(caller, target.id.clone(), Some(target))
            }
            (None, None) => bail!("the user opens a thread with a space; name it with --space"),
            // Numbered in the opener's space here, and held by a space here
            // or on another machine, unless it comments the opener's review
            // kept there.
            (Some(own), Some(to)) => {
                let located = daemon.spaces().space_anywhere(to).await?;
                ensure!(
                    *located.id() != own,
                    "a space opens a thread with another space"
                );
                if kind.is_none() {
                    let comment =
                        self.comment_elsewhere(daemon, caller, &located, &opening, written_in);
                    if let Some(thread) = comment.await? {
                        return Ok(thread);
                    }
                }
                // A severity starts a review only of a space the caller's
                // scope reaches, whose work it may review.
                let reached = self
                    .reaches(daemon, caller, located.id(), Question::Control)
                    .await?;
                let target = ThreadSpace::located(located);
                Opened {
                    upward: !reached,
                    ..Opened::by(caller, own, Some(target))
                }
            }
            (Some(own), None) => {
                let holder = self.coordinator_of(daemon, &own, Source::Agent).await?;
                Opened {
                    upward: true,
                    ..Opened::by(caller, own, holder)
                }
            }
        };
        let opened = Opened { kind, ..opened };
        let thread = (self.record_opened(daemon, caller, opened, opening, written_in)).await?;
        thread.context("a thread that joins no review is a question")
    }

    /// Open a comment of the pending review `caller`, a space of another
    /// machine, writes of the workspace `workspace` names, which this
    /// machine keeps, numbered in that workspace, with `opening`; none
    /// without such a review, for the caller's machine to open as a
    /// question.
    pub async fn open_comment(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        workspace: &SpaceSelector,
        opening: ThreadOpening,
    ) -> Result<Option<Thread>> {
        validate(&opening)?;
        let holder = ThreadSpace::of(&daemon.spaces().space(workspace).await?);
        let opened = Opened {
            opener: Some(self.speaker(daemon, caller).await?),
            only_comment: true,
            ..Opened::by(Caller::root(), holder.id.clone(), Some(holder))
        };
        self.record_opened(daemon, caller, opened, opening, &WrittenIn::PlainText)
            .await
    }

    /// Record `opened`, which `caller` opens with `opening` written where
    /// `written_in` says; none for a comment that joins no review.
    async fn record_opened(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        opened: Opened,
        opening: ThreadOpening,
        written_in: &WrittenIn,
    ) -> Result<Option<Thread>> {
        let outside = self.records.clone();
        let (name, severity) = (opening.name.clone(), opening.severity);
        let opening = (self.opening_post(daemon, caller, opening, written_in)).await?;
        let recorded = self
            .store
            .write(move |tx| {
                // A space reserved for removal takes no thread its cleanup
                // checks have not seen.
                outside
                    .spaces()
                    .require_taking_work(&tx.read(), &opened.space_id)?;
                let review = opened.joined_review(tx, &*outside, severity.is_some())?;
                if review.is_none() && opened.only_comment {
                    return Ok(None);
                }
                let (kind, finding) = joining(opened.kind, review, severity)?;
                let new = NewThread {
                    kind,
                    finding,
                    held: review.is_some(),
                    name: &name,
                    opener: opened.opener.as_ref().map_or(Opener::User, Opener::Space),
                    space_id: &opened.space_id,
                    holder: opened.holder.as_ref(),
                };
                let id = records::insert_thread(tx, &new)?;
                match &opening {
                    Some(opening) => opening.record(tx, id, &*outside).map(Some),
                    None => Ok(Some((records::reread(tx, id)?, delivery::changed()))),
                }
            })
            .await?;
        let Some((thread, follow_ups)) = recorded else {
            return Ok(None);
        };
        self.follow_up(daemon, follow_ups).await;
        Ok(Some(thread))
    }

    /// The opening post of a thread `caller` opens with `opening` written
    /// where `written_in` says: who makes it, its text and the
    /// references it makes; none for an empty
    /// thread, which has no post. The thread's transaction records the
    /// post, so a refused one leaves no thread behind.
    async fn opening_post(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        opening: ThreadOpening,
        written_in: &WrittenIn,
    ) -> Result<Option<Opening>> {
        let Some(text) = opening.post_text().map(str::to_owned) else {
            return Ok(None);
        };
        let code = self.new_code(daemon, caller, opening.code).await?;
        let mentions = self.mentions(daemon, caller, written_in, &text).await?;
        // The opener's side is checked against no holder.
        let poster = self
            .poster(daemon, caller, Some(Side::Opener), &Holder::User)
            .await?;
        Ok(Some(Opening {
            poster,
            text,
            code,
            mentions,
        }))
    }

    /// The party that takes what `source` passes up from the space `id`,
    /// here or on another machine, as a thread names it: none for space 0,
    /// the user.
    pub(crate) async fn coordinator_of(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        source: Source,
    ) -> Result<Option<ThreadSpace>> {
        let party = match self.route_up(daemon, id, source).await? {
            Recipients::Coordinator(id) | Recipients::Above(id) => id,
            Recipients::Spaces(_) => bail!("a thread sent up reaches one party"),
        };
        Ok(match party.unless_root() {
            Some(id) => Some(self.named_space(daemon, id).await),
            None => None,
        })
    }
}

impl Coordination {
    /// The comment `opening`, written where `written_in` says, opens of
    /// `caller`'s pending review of the workspace `located`, which the
    /// machine that runs that workspace keeps and opens; none for a space
    /// here, a chat, which no review is of, or without such a review. Only
    /// that machine knows whether it keeps one, so failing to ask it
    /// refuses the thread.
    async fn comment_elsewhere(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        located: &Located,
        opening: &ThreadOpening,
        written_in: &WrittenIn,
    ) -> Result<Option<Thread>> {
        let Located::Elsewhere { space, machine } = located else {
            return Ok(None);
        };
        if space.space.worktree.is_none() {
            return Ok(None);
        }
        let opening = (self.rendered_opening(daemon, caller, opening, written_in)).await?;
        let opened = ask_comment(daemon, caller, machine, &space.space.id, &opening);
        opened.await.with_context(|| {
            format!(
                "machine {} keeps any review of {} and could not open the thread as its \
                 comment; open a question with --kind question",
                machine.name,
                shoal_protocol::space_names::label(space.space.number, &space.space.name)
            )
        })
    }

    /// `opening`, its post's references written out by whole selector for
    /// another machine, which cannot resolve them where `caller` wrote them.
    pub(crate) async fn rendered_opening(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        opening: &ThreadOpening,
        written_in: &WrittenIn,
    ) -> Result<ThreadOpening> {
        let mut opening = opening.clone();
        if let Some(text) = opening.post_text_mut() {
            let rendered = self.rendered_whole(daemon, caller, written_in, text);
            *text = rendered.await?;
        }
        Ok(opening)
    }
}

/// Ask `machine` to open the comment `opening` opens of `caller`'s
/// pending review of its workspace `workspace`; none without such a
/// review.
async fn ask_comment(
    daemon: &dyn Daemon,
    caller: &Caller,
    machine: &Member,
    workspace: &SpaceId,
    opening: &ThreadOpening,
) -> Result<Option<Thread>> {
    let operation = Operation::Thread(ThreadMethod::OpenComment {
        workspace: SpaceSelector::id(workspace),
        opening: opening.clone(),
    });
    match daemon
        .relay()
        .ask_machine(machine, operation, caller)
        .await?
    {
        Body::SpaceThread(thread) => Ok(Some(*thread)),
        Body::Ok => Ok(None),
        body => bail!("machine {} answered a comment with {body:?}", machine.name),
    }
}

/// A thread to open: its kind, the space that opens it, none for the
/// user, the space it is numbered in and its holder, none for the user.
struct Opened {
    /// Without one, it comments the opener's pending review of its holder
    /// where it has one, and is a question otherwise.
    kind: Option<ThreadKind>,
    opener: Option<ThreadSpace>,
    space_id: SpaceId,
    holder: Option<ThreadSpace>,
    /// Whether it opens only as such a comment.
    only_comment: bool,
    /// Whether it goes to a space outside the opener's scope, such as its
    /// coordinator, which no review of the opener's is of.
    upward: bool,
}

impl Opened {
    /// A question `caller` opens, numbered in the space `space_id` and held
    /// by `holder`.
    fn by(caller: &Caller, space_id: SpaceId, holder: Option<ThreadSpace>) -> Self {
        Self {
            kind: None,
            opener: (caller.space_id.clone().unless_root()).map(ThreadSpace::here),
            space_id,
            holder,
            only_comment: false,
            upward: false,
        }
    }

    /// The pending review its opener writes of its holder, which a thread
    /// without a kind joins; a comment of `severity` towards a space below
    /// starts one.
    fn joined_review(
        &self,
        tx: &Write<'_>,
        outside: &dyn Records,
        severity: bool,
    ) -> Result<Option<ReviewId>> {
        match (self.kind, &self.holder) {
            (None, Some(holder)) => {
                let writer = self.opener.as_ref().map(|opener| &opener.id);
                let starts = severity && !self.upward;
                outside
                    .reviews()
                    .joined_review(tx, &holder.id, writer, starts)
            }
            _ => Ok(None),
        }
    }
}

/// Refuse an opening whose name or opening post a thread does not take.
fn validate(opening: &ThreadOpening) -> Result<()> {
    crate::validate::message(&opening.name).context("invalid thread name")?;
    if let Some(body) = &opening.body {
        posting::validate_text(body)?;
    }
    Ok(())
}

/// The kind and finding of a thread of `kind`, or without one of a
/// question, or a comment of `severity` of the pending review `review` it
/// joins; a severity marks only such a comment.
fn joining(
    kind: Option<ThreadKind>,
    review: Option<ReviewId>,
    severity: Option<Severity>,
) -> Result<(ThreadKind, Option<Finding>)> {
    Ok(match review {
        Some(review) => (
            ThreadKind::Review,
            Some(Finding {
                severity,
                review: Some(review),
                reviewer: false,
            }),
        ),
        None => {
            ensure!(
                severity.is_none(),
                "--severity marks a comment of your review of a workspace below; name it with \
                 --space"
            );
            (kind.unwrap_or(ThreadKind::Question), None)
        }
    })
}

/// Refuse a resolved thread, naming how to reopen it.
fn ensure_open(thread: &Thread) -> Result<()> {
    match &thread.resolution {
        None => Ok(()),
        Some(resolution) => bail!(
            "thread {} is {}; reopen it with shoal thread resolve {} --undo",
            thread.number.thread(),
            resolution.outcome.describe(),
            thread.number.thread()
        ),
    }
}

#[cfg(test)]
pub(crate) mod tests;
