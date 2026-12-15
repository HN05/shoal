//! How a thread's posts, forwards and resolutions reach the parties. Every
//! alert about a thread names it as its subject, so withdrawing the thread
//! takes back those still unread.
use crate::{Coordination, daemon::Daemon};
use shoal_store::{State, Write};

use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    model::Located,
    references::Mention,
    space_names::{SpaceName, SpaceSelector},
    threads::{Holder, Post, Sender, Side, Thread},
};

use crate::{
    alerts::{About, AlertKind, NewAlert},
    daemon::{PassedUp, Records},
    follow_ups::{FollowUp, FollowUps},
    notifications,
};
use shoal_daemon_base::signals::Wake;

mod texts;
pub(super) use texts::Texts;

/// Whom an alert about a thread goes to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Party {
    User,
    Space(SpaceId),
}

impl Party {
    /// The party the space `id` stands for: the user for space 0.
    pub(super) fn of_space(id: SpaceId) -> Self {
        match id.unless_root() {
            Some(id) => Self::Space(id),
            None => Self::User,
        }
    }

    pub(super) fn of_holder(holder: &Holder) -> Self {
        match holder {
            Holder::User => Self::User,
            Holder::Space(space) => Self::Space(space.id.clone()),
        }
    }

    fn space(&self) -> Option<&SpaceId> {
        match self {
            Self::Space(id) => Some(id),
            Self::User => None,
        }
    }

    /// The party on `side` of `thread`; none for Shoal.
    pub(super) fn of(thread: &Thread, side: Side) -> Option<Self> {
        match (side, thread.opener, &thread.holder) {
            (Side::Holder, _, Holder::User) => Some(Self::User),
            (Side::Holder, _, Holder::Space(holder)) => Some(Self::Space(holder.id.clone())),
            (Side::Opener, Sender::User, _) => Some(Self::User),
            (Side::Opener, Sender::Space, _) => thread.opener_id().cloned().map(Self::Space),
            (Side::Opener, Sender::Shoal, _) => None,
        }
    }

    /// Who sent `post`: its space, or the user; none for Shoal.
    pub(super) fn sender(post: &Post) -> Option<Self> {
        match (&post.space, post.sender) {
            (Some(space), _) => Some(Self::Space(space.id.clone())),
            (None, Sender::User) => Some(Self::User),
            (None, Sender::Space | Sender::Shoal) => None,
        }
    }
}

/// An alert for a space on another machine, which goes up there from the
/// space a thread is numbered in.
#[derive(Debug, PartialEq)]
pub struct Elsewhere {
    pub(super) to: SpaceId,
    from: SpaceId,
    name: SpaceName,
    texts: Texts,
    files: Vec<shoal_protocol::files::SentFile>,
}

/// `thread` as `reader` numbers it, canonically for none.
pub(super) fn read_by(thread: &Thread, reader: Option<&Party>) -> Thread {
    thread.clone().read_by(reader.and_then(Party::space))
}

/// The subject that names `thread` on its alerts.
pub(super) fn subject(thread: &Thread) -> String {
    format!("thread/{}", thread.id)
}

/// An alert of `kind` about `thread` with `message`, sent by `post`'s
/// sender, or by Shoal without a post.
fn alert(thread: &Thread, post: Option<&Post>, kind: AlertKind, message: String) -> NewAlert {
    let (sender, about) = match post.map(|post| (post.sender, &post.space)) {
        Some((sender, Some(space))) => (
            sender,
            About::space(space.name.as_ref().unwrap_or(&thread.space), &space.id),
        ),
        Some((sender, None)) => (sender, About::default()),
        None => (Sender::Shoal, About::default()),
    };
    let alert = NewAlert {
        sender,
        about: About {
            subject: Some(subject(thread)),
            ..about
        },
        references: post.map_or_else(Vec::new, |post| post.mentions().cloned().collect()),
        ..NewAlert::shoal(kind, About::default(), message)
    };
    alert.with_files(post.map_or(&[], |post| &post.files))
}

/// Deliver `message` of `kind` about `thread` from `post` to `party`, the
/// user in one line, in the caller's transaction; the alert's ID, none for
/// a space on another machine or a thread that holds its posts. A space
/// that takes no alert, as while it is being removed, is skipped and
/// logged. Adds what follows the alert to `follow_ups`.
pub(super) fn deliver(
    tx: &Write<'_>,
    outside: &dyn Records,
    thread: &Thread,
    post: Option<&Post>,
    to: &Party,
    texts: Texts,
    follow_ups: &mut FollowUps,
) -> Result<Option<i64>> {
    if thread.held {
        return Ok(None);
    }
    match to {
        Party::User => {
            let alert = alert(thread, post, texts.kind, texts.user);
            let recorded = notifications::insert(tx, &alert)?;
            if recorded.new {
                follow_ups.alert_user();
            }
            Ok(Some(recorded.id))
        }
        Party::Space(id) if !here(&tx.state(), id) => {
            let mentions: Vec<Mention> =
                post.map_or_else(Vec::new, |post| post.mentions().cloned().collect());
            follow_ups.add(FollowUp::PassUp(Elsewhere {
                to: id.clone(),
                from: thread.space_id.clone(),
                name: thread.space.clone(),
                texts: texts.rendered(&mentions),
                files: post.map(|post| post.files.clone()).unwrap_or_default(),
            }));
            Ok(None)
        }
        Party::Space(id) => {
            let workspace = shoal_store::spaces::workspace_row(&tx.state(), id).is_some();
            let texts = texts.for_recipient(workspace);
            let alert = alert(thread, post, texts.kind, texts.agent);
            match outside.alerts().queue_alert_in(tx, id, &alert) {
                Ok(queued) => {
                    if queued.new {
                        follow_ups.add_wake(Wake::Messages);
                    }
                    Ok(Some(queued.id))
                }
                Err(error) => {
                    crate::log!(
                        "thread {} not delivered to {id}: {error:#}",
                        thread.number.thread()
                    );
                    Ok(None)
                }
            }
        }
    }
}

/// Whether the space `id` is this machine's.
fn here(state: &State, id: &SpaceId) -> bool {
    shoal_store::spaces::exists(state, id)
}

/// Take back the unread alerts about `thread` that `party` has; whether
/// there were any.
pub(super) fn retract(tx: &Write<'_>, thread: &Thread, party: &Party) -> Result<bool> {
    let recipient = match party {
        Party::User => None,
        Party::Space(id) => Some(id),
    };
    Ok(shoal_daemon_base::alerts::retract_unread_about(
        tx,
        &subject(thread),
        recipient,
    ))
}

/// Deliver the newest post of `thread` to the current party of the side
/// across from it, then of its own side when someone else posted for that
/// party, or of both sides for a participant's post, and to the spaces
/// that linked it, each once and none to its sender, recording on the post
/// the alert that carried it to the side across.
pub(super) fn deliver_post(
    tx: &Write<'_>,
    outside: &dyn Records,
    thread: &Thread,
    follow_ups: &mut FollowUps,
) -> Result<()> {
    deliver_post_beyond(tx, outside, thread, Vec::new(), follow_ups)
}

/// [`deliver_post`] to all but the parties `told`, which heard of the post
/// otherwise.
pub(super) fn deliver_post_beyond(
    tx: &Write<'_>,
    outside: &dyn Records,
    thread: &Thread,
    told: Vec<Party>,
    follow_ups: &mut FollowUps,
) -> Result<()> {
    let Some(post) = thread.posts.last() else {
        return Ok(());
    };
    let mut reached = told;
    reached.extend(Party::sender(post));
    let sides = match post.side {
        Some(side) => [side.other(), side],
        None => [Side::Holder, Side::Opener],
    };
    for side in sides {
        let Some(party) = Party::of(thread, side) else {
            continue;
        };
        if reached.contains(&party) {
            continue;
        }
        let texts = Texts::post(thread, post, side);
        let alert = deliver(tx, outside, thread, Some(post), &party, texts, follow_ups)?;
        if let Some(alert) = alert
            && post.side.map(Side::other) == Some(side)
        {
            let alert = shoal_daemon_base::alerts::marked(&tx.state(), alert)?;
            super::records::set_alert(tx, post.id, alert)?;
        }
        reached.push(party);
    }
    for linker in super::records::linkers(&tx.state(), thread.id) {
        let linker = Party::of_space(linker);
        if !reached.contains(&linker) {
            let texts = Texts::linked(thread, post, &linker);
            deliver(tx, outside, thread, Some(post), &linker, texts, follow_ups)?;
        }
    }
    Ok(())
}

/// The follow-ups of a change of threads, before what its alerts add: the
/// waits for a post wake.
pub(super) fn changed() -> FollowUps {
    FollowUps::wake(Wake::Threads)
}

impl Coordination {
    /// Pass the thread's alert `elsewhere` up to its space's machine.
    pub(crate) async fn pass_up_thread_alert(&self, daemon: &dyn Daemon, elsewhere: Elsewhere) {
        let texts = elsewhere.texts;
        let workspace = texts.has_switch_reminder() && is_workspace(daemon, &elsewhere.to).await;
        let texts = texts.for_recipient(workspace);
        let event = PassedUp {
            name: &elsewhere.name,
            space: &elsewhere.from,
            kind: texts.kind,
            for_user: true,
            agent: Some(texts.agent),
            message: texts.user,
            files: &elsewhere.files,
        };
        let passed = Box::pin(daemon.relay().pass_up(elsewhere.to, event)).await;
        if let Err(error) = passed {
            crate::log!("thread alert for another machine not sent: {error:#}");
        }
    }
}

async fn is_workspace(daemon: &dyn Daemon, id: &SpaceId) -> bool {
    match daemon.spaces().space_anywhere(&SpaceSelector::id(id)).await {
        Ok(Located::Here(space)) => space.worktree().is_some(),
        Ok(Located::Elsewhere { space, .. }) => space.space.worktree.is_some(),
        Err(_) => false,
    }
}
