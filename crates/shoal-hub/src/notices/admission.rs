use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::hub::{
    link::Call,
    notices::{Fallback, Notice, NoticeId},
    routing::Told,
};

use super::cursor::{self, Channel, Cursor};
use crate::queue::Held;

pub(crate) struct Target {
    pub(crate) above: SpaceId,
    pub(crate) owner: MemberId,
}

pub(crate) struct Snapshot {
    pub(crate) machines: Vec<(MemberId, String)>,
    pub(crate) last: u64,
    pub(crate) target: Option<Target>,
    pub(crate) former_owner: Option<super::ownership::FormerOwner>,
}

pub(crate) enum Decision {
    Revoked,
    Duplicate,
    Superseded(Cursor),
    NoRoute(Cursor, SpaceId),
    Queue {
        cursor: Cursor,
        held: Box<Held>,
        recipients: Vec<MemberId>,
    },
}

pub(crate) fn decide(snapshot: Snapshot, id: NoticeId, mut notice: Notice) -> Decision {
    let Snapshot {
        machines,
        last,
        target,
        former_owner,
    } = snapshot;
    let Some((_, name)) = machines.iter().find(|(member, _)| *member == id.sender) else {
        return Decision::Revoked;
    };
    let Some(cursor) = cursor::accept(Channel::Accepted(id.sender.clone()), last, id.number) else {
        return Decision::Duplicate;
    };
    if let Some(previous) = former_owner
        && previous
            .issued
            .is_none_or(|issued| issued > previous.through)
    {
        return Decision::Superseded(cursor);
    }
    super::mark_files(&mut notice, name);
    let recipients = match &mut notice {
        Notice::Event { told, fallback } => {
            let Some(recipient) = event_target(target, Some(&id.sender), told, fallback) else {
                return Decision::NoRoute(cursor, told.above.clone());
            };
            vec![recipient]
        }
        Notice::Threads { .. } | Notice::PassOnMoved { .. } => machines
            .into_iter()
            .map(|(member, _)| member)
            .filter(|member| member != &id.sender)
            .collect(),
    };
    Decision::Queue {
        cursor,
        held: Box::new(held(id, notice)),
        recipients,
    }
}

pub(super) fn event_target(
    target: Option<Target>,
    sender: Option<&MemberId>,
    told: &mut Told,
    fallback: &mut Fallback,
) -> Option<MemberId> {
    if let Some(Target { above, owner }) = target
        && (!told.exact || above == told.above)
    {
        told.above = above;
        return Some(owner);
    }
    if *fallback == Fallback::User {
        let sender = sender?;
        told.above = SpaceId::root();
        told.exact = false;
        told.for_user = true;
        *fallback = Fallback::Log;
        return Some(sender.clone());
    }
    None
}

fn held(id: NoticeId, notice: Notice) -> Held {
    let summary = match &notice {
        Notice::Event { told, .. } => format!("an event for space {}", told.above),
        Notice::Threads { opener, .. } => format!("a thread change for space {opener}"),
        Notice::PassOnMoved { moved } => format!("a reparent of space {moved}"),
    };
    Held {
        sender: id.sender.clone(),
        sender_space: None,
        summary,
        call: Call::DeliverNotice { id, notice },
    }
}

#[cfg(test)]
mod tests;
