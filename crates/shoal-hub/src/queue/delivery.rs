use shoal_daemon_base::claims::ClaimKind;
use shoal_ids::member_ids::MemberId;
use shoal_protocol::{
    hub::{link::Reply, routing::HeldOutcome},
    protocol::{Body, Response},
};
use std::sync::Arc;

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
        let wake = self.deliveries.of(&member);
        loop {
            let to = Recipient::Link(&member);
            self.deliver_held(&*daemon, to).await;
            // What the hub holds meanwhile wakes it; a lost wake, at worst,
            // waits for the next look.
            tokio::select! {
                () = wake.notified() => {}
                () = tokio::time::sleep(SWEEP) => {}
            }
            let open = self.links.calls(&member);
            if !open.is_some_and(|calls| Arc::ptr_eq(&calls, &link)) {
                return;
            }
        }
    }

    pub(crate) async fn deliver_held_here(&self, daemon: &dyn Daemon) {
        match self.own_member().await {
            Ok(own) => self.deliver_held(daemon, Recipient::Here(&own)).await,
            Err(error) => log!("hub: could not deliver what it held here: {error:#}"),
        }
    }

    /// A call the machine received but never answered is not sent again, since
    /// it may have run.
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
        loop {
            let (to, now) = (member.clone(), UnixTime::now());
            let next = match self.store.write(move |tx| claim_first(tx, &to, now)).await {
                Ok(Some(next)) => next,
                Ok(None) => return,
                Err(error) => return log!("hub: could not read what it holds: {error:#}"),
            };
            let (seq, lapsed) = next;
            let call = lapsed.held.call.clone();
            let sent = match recipient {
                Recipient::Here(_) => self.answer_hub_call(daemon, call).await,
                Recipient::Link(member) => match self.links.calls(member) {
                    Some(calls) => calls.call(call).await,
                    None => return self.release_claim(seq).await,
                },
            };
            let outcome = match sent {
                Ok(reply) => refusal(&reply).map(|reason| HeldOutcome::Refused { reason }),
                Err(error) if error.is::<Unsent>() => return self.release_claim(seq).await,
                Err(error) if error.is::<Unanswered>() => Some(HeldOutcome::Unconfirmed),
                Err(error) => Some(HeldOutcome::Refused {
                    reason: format!("{error:#}"),
                }),
            };
            if let Some(outcome) = outcome {
                self.tell_sender(daemon, lapsed, outcome).await;
            }
            let removed = self.store.write(move |tx| {
                remove(tx, seq);
                Ok(())
            });
            if let Err(error) = removed.await {
                return log!("hub: could not drop a delivered call: {error:#}");
            }
        }
    }

    async fn release_claim(&self, seq: i64) {
        let released = self.store.write(move |tx| {
            release(tx, seq);
            Ok(())
        });
        let released = released.await;
        if let Err(error) = released {
            log!("hub: could not keep a held call for the next link: {error:#}");
        }
    }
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
