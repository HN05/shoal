use anyhow::Result;
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::hub::routing::Told;
use shoal_protocol::hub::{
    Member, PublicKey,
    link::{Call, Reply},
    notices::{Fallback, Notice, NoticeId},
};
use shoal_store::{State, Write};

use super::cursor::{self, Channel};
use crate::{
    Hub, directory, members, pool,
    queue::{self, Held},
    time::UnixTime,
};

impl Hub {
    pub(crate) async fn submit_notice(
        &self,
        authenticated: &MemberId,
        sender: Option<MemberId>,
        number: u64,
        notice: Notice,
    ) -> Result<Reply> {
        anyhow::ensure!(
            sender.as_ref() == Some(authenticated),
            "the notice names another sender"
        );
        let id = NoticeId {
            sender: authenticated.clone(),
            number,
        };
        Ok(match self.accept_notice(id, notice).await {
            Ok(reply) => reply,
            Err(error) => {
                crate::log!("hub: could not queue a notice: {error:#}");
                Reply::RetryNotice
            }
        })
    }

    pub(crate) async fn accept_notice(&self, id: NoticeId, notice: Notice) -> Result<Reply> {
        let own = self.own_member().await?;
        let key = self.hub_identity().await?.public.clone();
        let now = UnixTime::now();
        let routed = self
            .store
            .write(move |tx| accept(tx, &own, &key, id, notice, now))
            .await?;
        match routed {
            Admission::Revoked => Ok(Reply::Failed {
                message: "the hub revoked this machine's credential".into(),
            }),
            Admission::Duplicate => Ok(Reply::Delivered),
            Admission::Routed(recipients) => {
                self.wake_recipients(recipients);
                Ok(Reply::Delivered)
            }
            Admission::NoRoute(space) => {
                crate::log!("hub: no machine holds space {space} to receive its event");
                Ok(Reply::Delivered)
            }
        }
    }

    pub(crate) fn wake_recipients(&self, recipients: Vec<MemberId>) {
        for member in recipients {
            self.wake_delivery(&member);
        }
        self.dark.look();
    }
}

enum Admission {
    Revoked,
    Duplicate,
    Routed(Vec<MemberId>),
    NoRoute(SpaceId),
}

fn accept(
    tx: &Write<'_>,
    own: &MemberId,
    key: &PublicKey,
    id: NoticeId,
    notice: Notice,
    now: UnixTime,
) -> Result<Admission> {
    let machines = members::list(&tx.state(), key);
    let Some(sender) = machines.iter().find(|m| m.id == id.sender) else {
        return Ok(Admission::Revoked);
    };
    if !cursor::advance(tx, Channel::Accepted(id.sender.clone()), id.number) {
        return Ok(Admission::Duplicate);
    }
    let mut notice = notice;
    super::mark_files(&mut notice, &sender.name);
    let (notice, recipients) = route(&tx.state(), own, &id.sender, machines, notice);
    if recipients.is_empty()
        && let Notice::Event { told, .. } = &notice
    {
        return Ok(Admission::NoRoute(told.above.clone()));
    }
    let held = held(id, notice);
    for recipient in &recipients {
        queue::push(tx, recipient, &held, now, now + queue::LIFETIME)?;
    }
    Ok(Admission::Routed(recipients))
}

fn route(
    state: &State,
    own: &MemberId,
    sender: &MemberId,
    machines: Vec<Member>,
    mut notice: Notice,
) -> (Notice, Vec<MemberId>) {
    let Notice::Event { told, fallback } = &mut notice else {
        let others = machines
            .into_iter()
            .map(|member| member.id)
            .filter(|member| member != sender)
            .collect();
        return (notice, others);
    };
    let next = Some(told.above.clone());
    let target = event_target(state, own, sender, told, fallback, next);
    (notice, target.into_iter().collect())
}

pub(crate) fn event_target(
    state: &State,
    own: &MemberId,
    sender: &MemberId,
    told: &mut Told,
    fallback: &mut Fallback,
    next: Option<SpaceId>,
) -> Option<MemberId> {
    let target = next.and_then(|next| {
        let above = pool::above_unrecorded(state, &next);
        let owner = if told.exact && above != told.above {
            None
        } else if above.is_root() {
            Some(own.clone())
        } else {
            directory::records::owner_seen_by(state, &above, own)
        };
        owner
            .filter(|id| members::admitted(state, id))
            .map(|target| (above, target))
    });
    if let Some((above, target)) = target {
        told.above = above;
        return Some(target);
    }
    if *fallback == Fallback::User && members::admitted(state, sender) {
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
