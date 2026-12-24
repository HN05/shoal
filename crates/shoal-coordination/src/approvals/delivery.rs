use crate::{Coordination, daemon::Daemon};
use anyhow::Result;
use shoal_daemon_base::claims::{Claim, ClaimKind, Wanted};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::hub::notices::HandBack;

use super::{ApprovalRequest, notices, routing::PassedFrom};
use crate::{
    alerts::NewAlert,
    log,
    notifications::{About, AlertKind},
};

impl Coordination {
    /// Returns false when the alert cannot be queued, which only logs.
    pub async fn tell_space(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        kind: AlertKind,
        message: String,
    ) -> bool {
        let here = daemon
            .spaces()
            .find_space(id)
            .await
            .is_ok_and(|space| space.is_some());
        let queued = match here || !daemon.hub().runs_elsewhere(id).await {
            true => {
                let alert = NewAlert::shoal(kind, About::default(), message);
                daemon
                    .messages()
                    .queue_alert(id, alert, false)
                    .await
                    .map(drop)
            }
            false => daemon.relay().message_elsewhere(id, kind, message).await,
        };
        match queued {
            Ok(()) => true,
            Err(error) => {
                log!("approval message not queued: {error:#}");
                false
            }
        }
    }

    /// Give `request` back to the user where it cannot pass on.
    pub(super) async fn pass_on(
        &self,
        daemon: &dyn Daemon,
        request: &ApprovalRequest,
        from: PassedFrom<'_>,
    ) {
        let Err(error) = self.try_pass_on(daemon, request, from).await else {
            return;
        };
        log!(
            "approval {} not passed on: {error:#}",
            request.number.approval()
        );
        let holder = from.holder().and_then(SpaceId::unless_root);
        self.hand_back(daemon, request, holder.as_ref()).await;
    }

    /// Pass `request` on from where `from` says it waits, unless it was
    /// decided, withdrawn or passed on meanwhile.
    pub(super) async fn try_pass_on(
        &self,
        daemon: &dyn Daemon,
        request: &ApprovalRequest,
        from: PassedFrom<'_>,
    ) -> Result<()> {
        let _claim = self.claim_announcement(&request.key).await?;
        let stored = self.approval_by_key(&request.key).await?;
        let Some(held) = stored.filter(|stored| from.holds(stored)) else {
            return Ok(());
        };
        let (_, follow_ups) = self.route_among(daemon, &held, from, false).await?;
        self.follow_up(daemon, follow_ups).await;
        Ok(())
    }

    /// Announcement and withdrawal share this claim, so a request is never
    /// announced after its withdrawal.
    pub(super) async fn claim_announcement(&self, key: &str) -> Result<Claim> {
        let wanted = Wanted::exclusive(ClaimKind::Announcement, [key]);
        self.claims.take(wanted).await
    }

    /// Give `request` back to the user from `decider`, which could not
    /// take it, unless it was decided, withdrawn or routed elsewhere
    /// meanwhile. A failure is logged.
    pub(super) async fn hand_back(
        &self,
        daemon: &dyn Daemon,
        request: &ApprovalRequest,
        decider: Option<&SpaceId>,
    ) {
        let (key, decider) = (request.key.clone(), decider.cloned());
        let handed = (self.store)
            .write(move |tx| notices::hand_back(tx, &key, decider.as_ref()))
            .await;
        match handed {
            Ok(follow_ups) => self.follow_up(daemon, follow_ups).await,
            Err(error) => log!(
                "approval {} not given back: {error:#}",
                request.number.approval()
            ),
        }
    }

    /// Give the request `refused` names back to the user from its decider
    /// on another machine, which refused its announcement, unless it was
    /// decided, withdrawn or routed elsewhere meanwhile.
    pub async fn hand_back_refused(&self, daemon: &dyn Daemon, refused: HandBack) -> Result<()> {
        let follow_ups = (self.store)
            .write(move |tx| notices::hand_back(tx, &refused.approval, Some(&refused.decider)))
            .await?;
        self.follow_up(daemon, follow_ups).await;
        Ok(())
    }
}
