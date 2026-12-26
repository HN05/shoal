use anyhow::Result;
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::hub::routing::Told;
use shoal_protocol::hub::{
    PublicKey,
    link::Reply,
    notices::{Fallback, Notice, NoticeId},
};
use shoal_store::{State, Write};

use super::{
    admission::{self, Decision, Snapshot, Target},
    history::{self, Channel},
};
use crate::{Hub, directory, members, pool, queue, time::UnixTime};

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
        anyhow::ensure!(
            (1..=i64::MAX as u64).contains(&number),
            "the notice sequence is out of range"
        );
        if let Notice::Threads {
            order: Some(order), ..
        } = &notice
        {
            anyhow::ensure!(
                (1..=number).contains(order),
                "the thread order is outside the delivery sequence"
            );
        }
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
    let snapshot = snapshot(&tx.state(), own, key, &id, &notice);
    let decision = admission::decide(snapshot, id, notice);
    apply(tx, decision, now)
}

fn snapshot(
    state: &State,
    own: &MemberId,
    key: &PublicKey,
    id: &NoticeId,
    notice: &Notice,
) -> Snapshot {
    let machines = members::list(state, key)
        .into_iter()
        .map(|member| (member.id, member.name))
        .collect();
    let target = match notice {
        Notice::Event { told, .. } => target(state, own, &told.above),
        _ => None,
    };
    Snapshot {
        machines,
        last: Channel::Accepted(id.sender.clone()).last(state),
        target,
        former_owner: super::ownership::former_owner(state, id, notice),
    }
}

fn apply(tx: &Write<'_>, decision: Decision, now: UnixTime) -> Result<Admission> {
    Ok(match decision {
        Decision::Revoked => Admission::Revoked,
        Decision::Duplicate => Admission::Duplicate,
        Decision::Superseded(accepted) => {
            history::save(tx, accepted);
            Admission::Duplicate
        }
        Decision::NoRoute(accepted, space) => {
            history::save(tx, accepted);
            Admission::NoRoute(space)
        }
        Decision::Queue {
            accepted,
            held,
            recipients,
        } => {
            history::advance(tx, Channel::Issued, accepted.number);
            history::save(tx, accepted);
            let expires_at = now + queue::LIFETIME;
            let mut waiting = Vec::new();
            for recipient in &recipients {
                waiting.extend(queue::push(tx, recipient, &held, now, expires_at)?);
            }
            Admission::Routed(waiting)
        }
    })
}

fn target(state: &State, own: &MemberId, next: &SpaceId) -> Option<Target> {
    let above = pool::above_unrecorded(state, next);
    let owner = if above.is_root() {
        own.clone()
    } else {
        directory::records::owner_seen_by(state, &above, own)?
    };
    members::admitted(state, &owner).then_some(Target { above, owner })
}

pub(crate) fn event_target(
    state: &State,
    own: &MemberId,
    sender: &MemberId,
    told: &mut Told,
    fallback: &mut Fallback,
    next: Option<SpaceId>,
) -> Option<MemberId> {
    let target = next.and_then(|next| target(state, own, &next));
    let sender = members::admitted(state, sender).then_some(sender);
    admission::event_target(target, sender, told, fallback)
}
