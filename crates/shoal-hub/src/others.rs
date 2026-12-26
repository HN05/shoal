//! This machine's replica of the other machines' protocol records, which a
//! member keeps in its store and the hub's daemon reads from the hub's
//! rows. See `docs/design/hub.md#each-machines-replica`.
use std::{convert::Infallible, sync::Arc};

use anyhow::Result;
use shoal_core::config::Config;
use shoal_ids::member_ids::MemberId;
use shoal_store::watches::{Interest, Watch};
use tokio::sync::watch;

use crate::{
    Hub,
    daemon::Daemon,
    log,
    membership::{self, MembershipKind},
    reports::RETRY,
    time::UnixTime,
};
use following::{Following, Keeping};

mod following;
mod offered;
pub(crate) mod outlines;
mod peers;
pub(crate) mod records;
mod storing;

pub(crate) use offered::Offered;
pub use offered::{OtherRecords, OtherSpace, OthersChange, SpaceCopy};
pub(crate) use storing::forget;

/// Whose records this machine replicates, and as whom.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Network {
    Alone,
    Hub,
    Member(MemberId),
}

impl Hub {
    /// Keep the other machines' records of the network this machine is in.
    pub(crate) async fn keep_other_records(&self, daemon: &dyn Daemon) {
        let mut reloaded = self.config.watch();
        let mut joined = (self.store).watch_records([Interest::all::<MembershipKind>()]);
        loop {
            reloaded.borrow_and_update();
            joined.drain();
            let network = self.network(daemon);
            tokio::select! {
                never = self.replicate(&network) => match never {},
                () = self.network_left(daemon, &network, (&mut reloaded, &mut joined)) => {}
            }
        }
    }

    fn network(&self, daemon: &dyn Daemon) -> Network {
        if self.is_hub(daemon) {
            return Network::Hub;
        }
        match membership::load(&self.store.state()) {
            Some(joined) if !joined.revoked => Network::Member(joined.membership.member),
            _ => Network::Alone,
        }
    }

    async fn network_left(
        &self,
        daemon: &dyn Daemon,
        network: &Network,
        (reloaded, joined): (&mut watch::Receiver<Arc<Config>>, &mut Watch),
    ) {
        while self.network(daemon) == *network {
            tokio::select! {
                Ok(()) = reloaded.changed() => {}
                _ = joined.changed() => {}
            }
        }
    }

    async fn replicate(&self, network: &Network) -> Infallible {
        loop {
            let replicated = match network {
                Network::Alone => self.replicate_none().await,
                Network::Hub => self.replicate_rows().await,
                Network::Member(member) => self.replicate_from_hub(member).await,
            };
            let Err(error) = replicated;
            log!("hub: could not keep the other machines' records: {error:#}");
            tokio::time::sleep(RETRY).await;
        }
    }

    async fn replicate_none(&self) -> Result<Infallible> {
        self.others.offer_whole(OtherRecords::default());
        std::future::pending().await
    }

    /// Follow the hub's rows on this machine, which is the hub, as a member
    /// follows them over its link. The rows hold the records already, so
    /// this keeps no copy in the store.
    async fn replicate_rows(&self) -> Result<Infallible> {
        let own = self.own_member().await?;
        let mut following = Following::of_rows(&self.store.state());
        loop {
            let (mut follower, mut peer) = peers::within();
            let ended = tokio::select! {
                served = self.follow_records(&own, &mut follower) => served.map(|()| None),
                followed = self.follow(&mut peer, &mut following, &Keeping::Rows) => followed.map(Some),
            };
            self.stopped_following(&mut following, &Keeping::Rows, UnixTime::now())
                .await;
            match ended {
                Err(error) => log!("hub: could not follow its own rows: {error:#}"),
                Ok(None) => log!("hub: its own rows stopped following"),
                Ok(Some(never)) => match never {},
            }
            tokio::time::sleep(RETRY).await;
        }
    }

    /// Follow the hub's rows as `member` over each link to it, from the
    /// records the store keeps.
    async fn replicate_from_hub(&self, member: &MemberId) -> Result<Infallible> {
        let keeping = Keeping::Stored(member.clone());
        let mut following = self.stored_following().await?;
        self.offer_stored(&mut following);
        loop {
            let calls = self.member.linked_as(member).await;
            let Err(error) = self.follow_link(&calls, &mut following, &keeping).await;
            if self.member.link_of(&calls).is_none() {
                continue;
            }
            log!("hub: could not follow the other machines' records: {error:#}");
            tokio::select! {
                () = tokio::time::sleep(RETRY) => {}
                () = self.member.link_ends(&calls) => {}
            }
        }
    }
}

#[cfg(test)]
mod tests;
