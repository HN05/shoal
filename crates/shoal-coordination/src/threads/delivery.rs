//! Every alert about a thread names it as its subject, so withdrawing the
//! thread takes back those still unread.
use shoal_store::{State, Write};

use anyhow::Result;
use shoal_ids::{delivery_ids::DeliveryId, space_ids::SpaceId};
use shoal_protocol::{
    files::SentFile,
    hub::{
        notices::Fallback,
        routing::{Told, ToldAbout, ToldRecord},
    },
    references::Mention,
    threads::{Holder, Post, Sender, Side, Thread},
};

use crate::{
    alerts::{About, AlertKind, NewAlert},
    daemon::Records,
    follow_ups::FollowUps,
    notifications,
};
use shoal_daemon_base::signals::Wake;

mod texts;
pub(super) use texts::Texts;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Party {
    User,
    Space(SpaceId),
}

impl Party {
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

    pub(super) fn of(thread: &Thread, side: Side) -> Option<Self> {
        match (side, thread.opener, &thread.holder) {
            (Side::Holder, _, Holder::User) => Some(Self::User),
            (Side::Holder, _, Holder::Space(holder)) => Some(Self::Space(holder.id.clone())),
            (Side::Opener, Sender::User, _) => Some(Self::User),
            (Side::Opener, Sender::Space, _) => thread.opener_id().cloned().map(Self::Space),
            (Side::Opener, Sender::Shoal, _) => None,
        }
    }

    pub(super) fn sender(post: &Post) -> Option<Self> {
        match (&post.space, post.sender) {
            (Some(space), _) => Some(Self::Space(space.id.clone())),
            (None, Sender::User) => Some(Self::User),
            (None, Sender::Space | Sender::Shoal) => None,
        }
    }
}

pub(super) fn read_by(thread: &Thread, reader: Option<&Party>) -> Thread {
    thread.clone().read_by(reader.and_then(Party::space))
}

pub(super) fn subject(thread: &Thread) -> String {
    format!("thread/{}", thread.id)
}

fn alert(
    thread: &Thread,
    post: Option<&Post>,
    kind: AlertKind,
    message: String,
    references: Vec<Mention>,
) -> NewAlert {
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
        references,
        ..NewAlert::shoal(kind, About::default(), message)
    };
    alert.with_files(post.map_or(&[], |post| &post.files))
}

/// Returns the alert's ID, none for a space on another machine or a thread
/// that holds its posts. A space that refuses the alert, as while it is
/// being removed, is skipped and logged; a store failure fails the caller's
/// transaction.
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
            let alert = alert(thread, post, texts.kind, texts.user, Vec::new());
            let recorded = notifications::insert(tx, &alert)?;
            if recorded.new {
                follow_ups.alert_user();
            }
            Ok(Some(recorded.id))
        }
        Party::Space(id) if !here(&tx.state(), id) => {
            let files = post.map(|post| post.files.clone()).unwrap_or_default();
            let told = told_elsewhere(thread, id, texts, files);
            match outside.notices().record_event(tx, told, Fallback::User)? {
                Some(wake) => follow_ups.add_wake(wake),
                None => crate::log!(
                    "thread {} not delivered to {id}: this machine joined no network",
                    thread.number.thread()
                ),
            }
            Ok(None)
        }
        Party::Space(id) => {
            let workspace = shoal_store::spaces::workspace_row(&tx.state(), id).is_some();
            let texts = texts.for_recipient(workspace);
            let alert = alert(thread, post, texts.kind, texts.agent, texts.references);
            match outside.alerts().queue_alert_in(tx, id, &alert, false)? {
                Ok(queued) => {
                    if queued.new {
                        follow_ups.add_wake(Wake::Messages);
                    }
                    Ok(Some(queued.id))
                }
                Err(refused) => {
                    crate::log!(
                        "thread {} not delivered to {id}: {refused}",
                        thread.number.thread()
                    );
                    Ok(None)
                }
            }
        }
    }
}

/// The alert for the party `to` on another machine, which the user reads
/// should that party refuse it. The machine of `to` adds the reminder to
/// switch to the thread for a workspace's agent.
fn told_elsewhere(thread: &Thread, to: &SpaceId, texts: Texts, files: Vec<SentFile>) -> Told {
    let texts = texts.rendered();
    Told {
        above: to.clone(),
        about: Some(ToldAbout {
            space: thread.space_id.clone(),
            name: thread.space.clone(),
        }),
        for_user: true,
        exact: false,
        past_acting: false,
        record: ToldRecord::Thread {
            kind: texts.kind,
            agent: texts.agent,
            user: texts.user,
            workspace_note: texts.switch_reminder,
            files,
        },
        delivery: DeliveryId::generate(),
    }
}

fn here(state: &State, id: &SpaceId) -> bool {
    shoal_store::spaces::exists(state, id)
}

/// Whether the other side of `side` may have read part of `thread`: it
/// posted there, or this machine no longer keeps unread the alert of a post
/// `side` sent, as it read the alert or the read alert was pruned since.
pub(super) fn may_have_read(state: &State, thread: &Thread, side: Side) -> bool {
    let read = |post: &Post| match post.side {
        Some(posted) if posted == side => {
            (post.alert).is_some_and(|alert| !shoal_daemon_base::alerts::kept_unread(state, alert))
        }
        Some(_) => true,
        None => false,
    };
    (thread.posts.iter()).any(|post| post.speaks() && read(post))
}

/// Returns whether there were any.
pub(super) fn retract(tx: &Write<'_>, thread: &Thread, party: &Party) -> bool {
    let recipient = match party {
        Party::User => None,
        Party::Space(id) => Some(id),
    };
    shoal_daemon_base::alerts::retract_unread_about(tx, &subject(thread), recipient)
}

pub(super) fn deliver_post(
    tx: &Write<'_>,
    outside: &dyn Records,
    thread: &Thread,
    follow_ups: &mut FollowUps,
) -> Result<()> {
    deliver_post_beyond(tx, outside, thread, Vec::new(), follow_ups)
}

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

pub(super) fn changed() -> FollowUps {
    FollowUps::wake(Wake::Threads)
}
