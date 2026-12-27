use anyhow::Result;
use shoal_daemon_base::claims::ClaimKind;
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::{
    alerts::{Sent, selector},
    hub::{
        link::{Call, Reply},
        notices::{Fallback, Notice},
        routing::{HeldOutcome, Onward},
    },
    protocol::{Body, Response},
};
use shoal_retry::Delays;
use std::{collections::HashSet, sync::Arc, time::Duration};

use crate::{
    Hub,
    daemon::Daemon,
    log,
    session::{Calls, Unanswered, Unsent},
    time::UnixTime,
};

use super::{SWEEP, claim_first, release, remove, take_claimed};

pub(super) fn order_retries() -> Delays {
    Delays::new(
        backon::ExponentialBuilder::new()
            .with_min_delay(Duration::from_secs(1))
            .with_max_delay(Duration::from_secs(15))
            .with_jitter(),
    )
}

impl Hub {
    pub(crate) async fn keep_delivering(
        self: Arc<Self>,
        daemon: Arc<dyn Daemon>,
        member: MemberId,
        link: Arc<Calls>,
    ) {
        let deliveries = self.deliveries.of(&member);
        let mut retries = order_retries();
        loop {
            let wake = deliveries.notified();
            let to = Recipient::Link(&member);
            let delay = self.delivery_delay(&*daemon, to, &mut retries).await;
            // What the hub holds meanwhile wakes it; a lost wake, at worst,
            // waits for the next look.
            tokio::select! {
                () = wake => {}
                () = tokio::time::sleep(delay) => {}
            }
            let open = self.links.calls(&member);
            if !open.is_some_and(|calls| Arc::ptr_eq(&calls, &link)) {
                return;
            }
        }
    }

    pub(crate) async fn keep_delivering_here(&self, daemon: &dyn Daemon) {
        let mut reloaded = self.config.watch();
        let mut retries = order_retries();
        loop {
            if self.is_hub(daemon)
                && let Ok(own) = self.own_member().await
            {
                let deliveries = self.deliveries.of(&own);
                let wake = deliveries.notified();
                let delay = self
                    .delivery_delay(daemon, Recipient::Here(&own), &mut retries)
                    .await;
                tokio::select! {
                    _ = reloaded.changed() => {}
                    () = wake => {}
                    () = tokio::time::sleep(delay) => {}
                }
            } else {
                tokio::select! {
                    _ = reloaded.changed() => {}
                    () = tokio::time::sleep(SWEEP) => {}
                }
            }
        }
    }

    pub(super) async fn delivery_delay(
        &self,
        daemon: &dyn Daemon,
        recipient: Recipient<'_>,
        retries: &mut Delays,
    ) -> Duration {
        if self.deliver_held(daemon, recipient).await {
            return retries.take();
        }
        retries.reset();
        SWEEP
    }

    pub(super) async fn deliver_held(&self, daemon: &dyn Daemon, recipient: Recipient<'_>) -> bool {
        self.deliver_pass(daemon, recipient)
            .await
            .unwrap_or_else(|error| {
                log!(
                    "hub: could not deliver to {}: {error:#}",
                    recipient.member()
                );
                false
            })
    }

    async fn deliver_pass(&self, daemon: &dyn Daemon, recipient: Recipient<'_>) -> Result<bool> {
        let member = recipient.member();
        let _delivering = self.claim(ClaimKind::HubDelivery, member.as_str()).await?;
        self.drop_expired(daemon).await?;
        let to = member.clone();
        let unfinished = self.store.write(move |tx| take_claimed(tx, &to)).await?;
        self.wake_others(&unfinished.released_to, member);
        for lapsed in unfinished.uncertain {
            self.tell_sender(daemon, lapsed, HeldOutcome::Unconfirmed)
                .await;
        }
        let mut waiting = Arc::new(HashSet::new());
        loop {
            let (to, now) = (member.clone(), UnixTime::now());
            let skipped = waiting.clone();
            let Some(next) = self
                .store
                .write(move |tx| claim_first(tx, &to, now, &skipped))
                .await?
            else {
                return Ok(!waiting.is_empty());
            };
            match self.deliver_one(daemon, recipient, next).await? {
                Delivery::Next => {}
                Delivery::WaitForOrder(opener) => {
                    Arc::make_mut(&mut waiting).insert(opener);
                }
                Delivery::Stop => return Ok(!waiting.is_empty()),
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
                None => return self.release_claim(recipient, seq, Delivery::Stop).await,
            },
            Recipient::Link(_) => None,
        };
        let call = lapsed.held.call.clone();
        let sent = match recipient {
            Recipient::Here(_) => self.answer_hub_call(daemon, call).await,
            Recipient::Link(member) => match self.links.calls(member) {
                Some(calls) => calls.call(call).await,
                None => return self.release_claim(recipient, seq, Delivery::Stop).await,
            },
        };
        match disposition(&lapsed.held.call, sent) {
            Disposition::WaitForOrder(opener) => {
                return self
                    .release_claim(recipient, seq, Delivery::WaitForOrder(opener))
                    .await;
            }
            Disposition::Retry => return self.release_claim(recipient, seq, Delivery::Stop).await,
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

    async fn continue_event(&self, seq: i64, next: Option<Onward>) -> Result<Delivery> {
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

    /// Its space may have moved to another machine since the call was
    /// claimed, and that machine's delivery found nothing to take then.
    async fn release_claim(
        &self,
        recipient: Recipient<'_>,
        seq: i64,
        then: Delivery,
    ) -> Result<Delivery> {
        let waits_for = self.store.write(move |tx| release(tx, seq)).await?;
        self.wake_others(waits_for.iter(), recipient.member());
        Ok(then)
    }

    /// The pass over `recipient` goes on, so waking it would only skip its
    /// pause before a retry.
    fn wake_others<'m>(
        &self,
        machines: impl IntoIterator<Item = &'m MemberId>,
        recipient: &MemberId,
    ) {
        for machine in machines.into_iter().filter(|machine| *machine != recipient) {
            self.wake_delivery(machine);
        }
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
        Body::Sent(sent) => unreached(&sent),
        _ => None,
    })
}

/// Why each member that a set's alert did not reach has none.
fn unreached(sent: &Sent) -> Option<String> {
    let refused = (sent.reached.refused.iter())
        .map(|refused| format!("{}: {}", refused.space.label(), refused.error));
    let missing = (sent.reached.missing.iter())
        .map(|missing| format!("{}: {}", missing.space, missing.error));
    let each: Vec<String> = refused.chain(missing).collect();
    let alert = match sent.alerts.as_slice() {
        [number] => format!("alert {}", selector(*number)),
        _ => "the alert".to_owned(),
    };
    (!each.is_empty()).then(|| format!("{alert} did not reach {}", each.join("; ")))
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Disposition {
    Retry,
    WaitForOrder(SpaceId),
    Continue(Option<Onward>),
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
        Ok(reply @ Reply::Answered(_)) if notice.is_none() => {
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
            fallback: Fallback::User | Fallback::HandBack(_),
            ..
        }) => Disposition::Continue(None),
        Some(_) => Disposition::Refused(reason),
        None => Disposition::Report(HeldOutcome::Refused { reason }),
    }
}

#[cfg(test)]
impl Hub {
    pub(crate) async fn deliver_held_here(&self, daemon: &dyn Daemon) {
        let own = self.own_member().await.unwrap();
        self.deliver_held(daemon, Recipient::Here(&own)).await;
    }

    /// Deliver what the hub holds for `member` over its link.
    pub(crate) async fn deliver_held_to(&self, daemon: &dyn Daemon, member: &MemberId) {
        self.deliver_held(daemon, Recipient::Link(member)).await;
    }
}
