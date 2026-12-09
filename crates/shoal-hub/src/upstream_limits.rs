//! The upstream limits a hub's machines share, which
//! [upstream limits](../../../docs/design/hub.md#upstream-limits) describes:
//! a member's link carries its reports and the hub's news, and the hub
//! relays them.
use std::sync::Arc;

use anyhow::{Result, bail};
use shoal_daemon_base::shared_limits::SharedLimits;
use shoal_ids::member_ids::MemberId;
use shoal_protocol::hub::{link::Call, upstream_limits::LimitNews};
use tokio::sync::broadcast::error::RecvError;

use crate::{
    Hub,
    daemon::Daemon,
    log,
    messages::{Messages, write_message},
    polls::expect_delivered,
    reports::RETRY,
    session::Calls,
    streams::{Incoming, Outgoing},
};

pub(crate) mod relay;

use relay::Relay;

/// Forgets the other machines' upstream limits once dropped, as when the
/// link that brought them ends.
struct Forgetting<'a>(&'a SharedLimits);

impl Drop for Forgetting<'_> {
    fn drop(&mut self) {
        self.0.forget_others();
    }
}

impl Hub {
    /// Share this machine's upstream limits over its link for as long as it
    /// stays open, again once [`RETRY`] passes after a failure.
    pub(crate) async fn keep_sharing_limits(&self, calls: &Calls) -> std::convert::Infallible {
        loop {
            if let Err(error) = self.share_limits(calls).await {
                log!("hub: could not share this machine's upstream limits: {error:#}");
            }
            tokio::time::sleep(RETRY).await;
        }
    }

    /// Follow the other machines' upstream limits and report this
    /// machine's, whole and then each change, until either fails. This
    /// machine then forgets the others' limits and acts on its own, since
    /// it could neither hear of their lifts nor probe a limit only another
    /// machine met.
    async fn share_limits(&self, calls: &Calls) -> Result<()> {
        let incoming = calls.stream(Call::FollowLimits).await?;
        let _forgetting = Forgetting(&self.shared_limits);
        tokio::select! {
            taken = self.take_limit_news(incoming) => taken,
            reported = self.report_limits(calls) => reported,
        }
    }

    /// Take the hub's news of the other machines' upstream limits from
    /// `incoming` until it ends.
    async fn take_limit_news(&self, incoming: Incoming) -> Result<()> {
        let mut messages = Messages::new(incoming);
        while let Some(news) = messages.next::<LimitNews>().await? {
            self.shared_limits.take(news);
        }
        bail!("the hub ended the stream of upstream limits")
    }

    /// Report this machine's upstream limits to the hub, then each change,
    /// until a call fails.
    async fn report_limits(&self, calls: &Calls) -> Result<()> {
        let mut reports = self.shared_limits.reports();
        loop {
            let report = reports.borrow_and_update().clone();
            expect_delivered(calls.call(Call::ReportLimits { report }).await?)?;
            reports.changed().await?;
        }
    }

    /// As the hub: write the other machines' upstream limits on `out`, the
    /// stream `member` follows them on: all of them at once, then each
    /// change, until the member stops reading or falls too far behind. The
    /// member then follows them again.
    pub(crate) fn serve_limit_news(self: &Arc<Self>, member: MemberId, mut out: Outgoing) {
        let hub = self.clone();
        tokio::spawn(async move {
            let served = async {
                let following = hub.limit_relay.follow(&member);
                write_message(&mut out, &following.first).await?;
                let mut changes = following.news;
                loop {
                    let news = tokio::select! {
                        news = changes.recv() => news?,
                        () = out.closed() => return Ok(()),
                    };
                    if let Some(news) = Relay::taken(&member, news) {
                        write_message(&mut out, &news).await?;
                    }
                }
            };
            let served: Result<()> = served.await;
            out.end(served.err().map(|error| format!("{error:#}")))
                .await;
        });
    }

    /// As the hub: share this machine's upstream limits through the relay
    /// while this daemon takes the hub role.
    pub(crate) async fn keep_own_limits(&self, daemon: &dyn Daemon) {
        let mut reloaded = self.config.watch();
        loop {
            if self.is_hub(daemon) {
                tokio::select! {
                    shared = self.share_own_limits(daemon) => {
                        if let Err(error) = shared {
                            log!("hub: could not share this machine's upstream limits here: {error:#}");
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

    /// Share this machine's upstream limits through the relay directly, as
    /// a member does over its link, until it falls too far behind the
    /// relay.
    async fn share_own_limits(&self, daemon: &dyn Daemon) -> Result<()> {
        let own = self.own_machine(daemon).await?;
        let (relay, shared) = (&self.limit_relay, &self.shared_limits);
        let following = relay.follow(&own.id);
        shared.take(following.first);
        let (mut changes, mut reports) = (following.news, shared.reports());
        loop {
            let report = reports.borrow_and_update().clone();
            relay.report_while(own.id.clone(), own.name.clone(), report, || true);
            tokio::select! {
                news = changes.recv() => match news {
                    Ok(news) => {
                        if let Some(news) = Relay::taken(&own.id, news) {
                            shared.take(news);
                        }
                    }
                    Err(RecvError::Lagged(_)) => bail!("fell behind the upstream limits"),
                    Err(RecvError::Closed) => return Ok(()),
                },
                changed = reports.changed() => changed?,
            }
        }
    }
}
