use std::sync::Arc;

use anyhow::{Context as _, Result, anyhow, bail};
use shoal_daemon_base::shared_polls::SharedPolls;
use shoal_ids::member_ids::MemberId;
use shoal_protocol::{
    hub::{
        link::{Call, Reply},
        polls::PollNews,
    },
    time::UnixTime,
};
use tokio::sync::broadcast::error::RecvError;

use crate::{
    Hub,
    daemon::Daemon,
    log, membership,
    messages::{Messages, write_message},
    reports::RETRY,
    session::Calls,
    streams::{Incoming, Outgoing},
};

pub(crate) mod relay;

struct Leaving<'a>(&'a SharedPolls);

impl Drop for Leaving<'_> {
    fn drop(&mut self) {
        self.0.leave();
    }
}

impl Hub {
    pub(crate) async fn keep_sharing_polls(&self, calls: &Calls) -> std::convert::Infallible {
        loop {
            if let Err(error) = self.share_polls(calls).await {
                log!("hub: could not share this machine's polls: {error:#}");
            }
            tokio::time::sleep(RETRY).await;
        }
    }

    async fn share_polls(&self, calls: &Calls) -> Result<()> {
        let joined = membership::load(&self.store.state());
        let own = joined
            .context("this machine joined no network")?
            .membership
            .member;
        let incoming = calls.stream(Call::FollowPolls).await?;
        self.shared_polls.join(own);
        let _leaving = Leaving(&self.shared_polls);
        tokio::select! {
            taken = self.take_poll_news(incoming) => taken,
            reported = report_polls(&self.shared_polls, calls) => reported,
            sent = send_shared_reads(&self.shared_polls, calls) => sent,
        }
    }

    async fn take_poll_news(&self, incoming: Incoming) -> Result<()> {
        let mut messages = Messages::new(incoming);
        while let Some(news) = messages.next::<PollNews>().await? {
            self.shared_polls.take(news, UnixTime::now());
        }
        bail!("the hub ended the stream of shared polls")
    }

    pub(crate) fn serve_poll_news(self: &Arc<Self>, member: MemberId, mut out: Outgoing) {
        let hub = self.clone();
        tokio::spawn(async move {
            let served = async {
                let following = hub.poll_relay.follow(&member);
                // Each read ages until it is written, behind those before it.
                for relayed in following.first {
                    write_message(&mut out, &relayed.written()).await?;
                }
                let mut changes = following.news;
                loop {
                    let relayed = tokio::select! {
                        relayed = changes.recv() => relayed?,
                        () = out.closed() => return Ok(()),
                    };
                    if let Some(news) = hub.poll_relay.taken(&member, relayed) {
                        write_message(&mut out, &news).await?;
                    }
                }
            };
            let served: Result<()> = served.await;
            out.end(served.err().map(|error| format!("{error:#}")))
                .await;
        });
    }

    pub(crate) async fn keep_own_polls(&self, daemon: &dyn Daemon) {
        let mut reloaded = self.config.watch();
        loop {
            if self.is_hub(daemon) {
                tokio::select! {
                    shared = self.share_own_polls() => {
                        if let Err(error) = shared {
                            log!("hub: could not share this machine's polls here: {error:#}");
                        }
                        tokio::time::sleep(RETRY).await;
                        continue;
                    }
                    () = self.hub_role_ended(daemon) => {}
                }
            } else if reloaded.changed().await.is_err() {
                return;
            }
            reloaded.borrow_and_update();
        }
    }

    async fn share_own_polls(&self) -> Result<()> {
        let own = self.own_member().await?;
        let shared = &self.shared_polls;
        let following = self.poll_relay.follow(&own);
        shared.join(own.clone());
        let _leaving = Leaving(shared);
        let _left = LeavingRelay(&self.poll_relay, own.clone());
        for relayed in following.first {
            shared.take(relayed.written(), UnixTime::now());
        }
        let (mut changes, mut announced) = (following.news, shared.announcements());
        let mut reads = shared.reads_to_share();
        self.poll_relay
            .report(own.clone(), announced.borrow_and_update().clone());
        loop {
            tokio::select! {
                relayed = changes.recv() => match relayed {
                    Ok(relayed) => {
                        if let Some(news) = self.poll_relay.taken(&own, relayed) {
                            shared.take(news, UnixTime::now());
                        }
                    }
                    Err(RecvError::Lagged(_)) => bail!("fell behind the shared polls"),
                    Err(RecvError::Closed) => return Ok(()),
                },
                changed = announced.changed() => {
                    changed?;
                    let report = announced.borrow_and_update().clone();
                    self.poll_relay.report(own.clone(), report);
                }
                read = reads.recv() => match read {
                    Ok(unsent) => self.poll_relay.share(own.clone(), unsent.aged()),
                    // A read it missed only makes the others wait for the next.
                    Err(RecvError::Lagged(_)) => {}
                    Err(RecvError::Closed) => return Ok(()),
                },
            }
        }
    }
}

struct LeavingRelay<'a>(&'a relay::Relay, MemberId);

impl Drop for LeavingRelay<'_> {
    fn drop(&mut self) {
        self.0.leave(&self.1);
    }
}

async fn report_polls(shared: &SharedPolls, calls: &Calls) -> Result<()> {
    let mut announced = shared.announcements();
    loop {
        let report = announced.borrow_and_update().clone();
        expect_delivered(calls.call(Call::ReportPolls { report }).await?)?;
        announced.changed().await?;
    }
}

async fn send_shared_reads(shared: &SharedPolls, calls: &Calls) -> Result<()> {
    let mut reads = shared.reads_to_share();
    loop {
        let unsent = match reads.recv().await {
            Ok(unsent) => unsent,
            // A read it missed only makes the others wait for the next.
            Err(RecvError::Lagged(_)) => continue,
            Err(RecvError::Closed) => return Ok(()),
        };
        let read = unsent.aged();
        expect_delivered(calls.call(Call::SharePoll { read }).await?)?;
    }
}

pub(crate) fn expect_delivered(reply: Reply) -> Result<()> {
    match reply {
        Reply::Delivered => Ok(()),
        reply => Err(anyhow!("the hub answered with an unexpected {reply:?}")),
    }
}
