use anyhow::Result;
use shoal_daemon_base::claims::ClaimKind;
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::{
    hub::{
        link::{Call, Reply},
        notices::{Fallback, Notice},
        routing::HeldOutcome,
    },
    protocol::{Body, Response},
};
use std::{collections::HashSet, sync::Arc};

use crate::{
    Hub,
    daemon::Daemon,
    log,
    session::{Calls, Unanswered, Unsent},
    time::UnixTime,
};

use super::{SWEEP, claim_first, release, remove, take_claimed};

impl Hub {
    pub(crate) async fn keep_delivering(
        self: Arc<Self>,
        daemon: Arc<dyn Daemon>,
        member: MemberId,
        link: Arc<Calls>,
    ) {
        let deliveries = self.deliveries.of(&member);
        loop {
            let wake = deliveries.notified();
            let to = Recipient::Link(&member);
            self.deliver_held(&*daemon, to).await;
            // What the hub holds meanwhile wakes it; a lost wake, at worst,
            // waits for the next look.
            tokio::select! {
                () = wake => {}
                () = tokio::time::sleep(SWEEP) => {}
            }
            let open = self.links.calls(&member);
            if !open.is_some_and(|calls| Arc::ptr_eq(&calls, &link)) {
                return;
            }
        }
    }

    pub(crate) async fn keep_delivering_here(&self, daemon: &dyn Daemon) {
        let mut reloaded = self.config.watch();
        loop {
            if self.is_hub(daemon)
                && let Ok(own) = self.own_member().await
            {
                let deliveries = self.deliveries.of(&own);
                let wake = deliveries.notified();
                self.deliver_held(daemon, Recipient::Here(&own)).await;
                tokio::select! {
                    _ = reloaded.changed() => {}
                    () = wake => {}
                    () = tokio::time::sleep(SWEEP) => {}
                }
            } else {
                tokio::select! {
                    _ = reloaded.changed() => {}
                    () = tokio::time::sleep(SWEEP) => {}
                }
            }
        }
    }

    pub(crate) async fn deliver_held_here(&self, daemon: &dyn Daemon) {
        match self.own_member().await {
            Ok(own) => self.deliver_held(daemon, Recipient::Here(&own)).await,
            Err(error) => log!("hub: could not deliver what it held here: {error:#}"),
        }
    }

    pub(super) async fn deliver_held(&self, daemon: &dyn Daemon, recipient: Recipient<'_>) {
        let member = recipient.member();
        let _delivering = match self.claim(ClaimKind::HubDelivery, member.as_str()).await {
            Ok(claim) => claim,
            Err(error) => return log!("hub: could not claim the delivery to {member}: {error:#}"),
        };
        if let Err(error) = self.drop_expired(daemon).await {
            return log!("hub: could not drop expired calls: {error:#}");
        }
        // Sent before the hub stopped, without its machine's answer.
        let to = member.clone();
        match self.store.write(move |tx| take_claimed(tx, &to)).await {
            Ok(uncertain) => {
                for lapsed in uncertain {
                    self.tell_sender(daemon, lapsed, HeldOutcome::Unconfirmed)
                        .await;
                }
            }
            Err(error) => return log!("hub: could not read what it held: {error:#}"),
        }
        let mut waiting = Arc::new(HashSet::new());
        loop {
            let (to, now) = (member.clone(), UnixTime::now());
            let skipped = waiting.clone();
            let next = match self
                .store
                .write(move |tx| claim_first(tx, &to, now, &skipped))
                .await
            {
                Ok(Some(next)) => next,
                Ok(None) => return,
                Err(error) => return log!("hub: could not read what it holds: {error:#}"),
            };
            match self.deliver_one(daemon, recipient, next).await {
                Ok(Delivery::Next) => {}
                Ok(Delivery::WaitForOrder(opener)) => {
                    Arc::make_mut(&mut waiting).insert(opener);
                }
                Ok(Delivery::Stop) => return,
                Err(error) => return log!("hub: could not settle a held call: {error:#}"),
            }
        }
    }

    async fn deliver_one(
        &self,
        daemon: &dyn Daemon,
        recipient: Recipient<'_>,
        (seq, lapsed): (i64, super::Lapsed),
    ) -> Result<Delivery> {
        let _operation = match recipient {
            Recipient::Here(_) => match self.gates.operation_unless_exiting().await {
                Some(guard) => Some(guard),
                None => return self.release_claim(seq, Delivery::Stop).await,
            },
            Recipient::Link(_) => None,
        };
        let call = lapsed.held.call.clone();
        let sent = match recipient {
            Recipient::Here(_) => self.answer_hub_call(daemon, call).await,
            Recipient::Link(member) => match self.links.calls(member) {
                Some(calls) => calls.call(call).await,
                None => return self.release_claim(seq, Delivery::Stop).await,
            },
        };
        match disposition(&lapsed.held.call, sent) {
            Disposition::WaitForOrder(opener) => {
                return self
                    .release_claim(seq, Delivery::WaitForOrder(opener))
                    .await;
            }
            Disposition::Retry => return self.release_claim(seq, Delivery::Stop).await,
            Disposition::Continue(next) => return self.continue_event(seq, next).await,
            Disposition::Report(outcome) => self.tell_sender(daemon, lapsed, outcome).await,
            Disposition::Refused(reason) => log!("hub: {} refused: {reason}", lapsed.held.summary),
            Disposition::Delivered => {}
        }
        self.store
            .write(move |tx| {
                remove(tx, seq);
                Ok(Delivery::Next)
            })
            .await
    }

    async fn continue_event(&self, seq: i64, next: Option<SpaceId>) -> Result<Delivery> {
        let own = self.own_member().await?;
        let target = self
            .store
            .write(move |tx| super::continue_event(tx, seq, &own, next))
            .await?;
        if let Some(target) = target {
            self.wake_delivery(&target);
        }
        Ok(Delivery::Next)
    }

    async fn release_claim(&self, seq: i64, then: Delivery) -> Result<Delivery> {
        self.store
            .write(move |tx| {
                release(tx, seq);
                Ok(then)
            })
            .await
    }
}

enum Delivery {
    Next,
    WaitForOrder(SpaceId),
    Stop,
}

#[derive(Clone, Copy)]
pub(super) enum Recipient<'a> {
    Link(&'a MemberId),
    Here(&'a MemberId),
}

impl<'a> Recipient<'a> {
    fn member(self) -> &'a MemberId {
        match self {
            Self::Link(member) | Self::Here(member) => member,
        }
    }
}

pub(super) fn refusal(reply: &Reply) -> Option<String> {
    let Reply::Answered(answered) = reply else {
        return None;
    };
    let mut responses = (answered.frames.iter())
        .filter_map(|frame| serde_json::from_value::<Response>(frame.clone()).ok());
    responses.find_map(|response| match response.body {
        Body::Error { message, .. } => Some(message),
        _ => None,
    })
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Disposition {
    Retry,
    WaitForOrder(SpaceId),
    Continue(Option<SpaceId>),
    Report(HeldOutcome),
    Refused(String),
    Delivered,
}

pub(crate) fn disposition(call: &Call, sent: Result<Reply>) -> Disposition {
    let notice = match call {
        Call::DeliverNotice { notice, .. } => Some(notice),
        _ => None,
    };
    let reason = match sent {
        Ok(Reply::Delivered) => return Disposition::Delivered,
        Ok(Reply::RetryNotice) if notice.is_some() => {
            if let Some(Notice::Threads { opener, .. }) = notice {
                return Disposition::WaitForOrder(opener.clone());
            }
            return Disposition::Retry;
        }
        Ok(Reply::PassNoticeUp(next)) if matches!(notice, Some(Notice::Event { .. })) => {
            return Disposition::Continue(Some(next));
        }
        Ok(reply @ Reply::Answered(_))
            if notice.is_none() || matches!(notice, Some(Notice::PassOnMoved { .. })) =>
        {
            let Some(reason) = refusal(&reply) else {
                return Disposition::Delivered;
            };
            reason
        }
        Ok(_) if notice.is_some() => return Disposition::Retry,
        Ok(_) => return Disposition::Delivered,
        Err(error) if error.is::<Unsent>() => return Disposition::Retry,
        Err(error) if error.is::<Unanswered>() => {
            return match notice {
                Some(_) => Disposition::Retry,
                None => Disposition::Report(HeldOutcome::Unconfirmed),
            };
        }
        Err(error) => format!("{error:#}"),
    };
    match notice {
        Some(Notice::Event {
            fallback: Fallback::User,
            ..
        }) => Disposition::Continue(None),
        Some(_) => Disposition::Refused(reason),
        None => Disposition::Report(HeldOutcome::Refused { reason }),
    }
}
