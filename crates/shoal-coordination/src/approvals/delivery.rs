use crate::{Coordination, daemon::Daemon};
use anyhow::Result;
use shoal_daemon_base::claims::{Claim, ClaimKind, Wanted};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::hub::notices::HandBack;

use super::{
    ApprovalRequest, DecisionStatus, Released, notices, routing::PassedFrom, store::give_back,
    text::RequestText,
};
use crate::{
    alerts::NewAlert,
    log,
    notifications::{About, AlertKind},
};

impl Coordination {
    pub(crate) async fn announce_withdrawal(&self, daemon: &dyn Daemon, request: &ApprovalRequest) {
        let message = request.withdrawal_notification();
        if let Some(decider) = &request.decider
            && self
                .tell_space(
                    daemon,
                    decider,
                    AlertKind::ApprovalWithdrawn,
                    format!("{}: {message}", request.space_name()),
                )
                .await
        {
            return;
        }
        self.notify_about(
            daemon,
            About {
                name: request.space.clone(),
                id: Some(request.space_id.clone()),
                subject: None,
            },
            AlertKind::ApprovalWithdrawn,
            message,
        )
        .await;
    }

    pub(crate) async fn tell_requester(&self, daemon: &dyn Daemon, request: &ApprovalRequest) {
        if request.awaited() {
            return;
        }
        let message = request.decision_message();
        (self.tell_space(
            daemon,
            &request.space_id,
            AlertKind::ApprovalDecided,
            message,
        ))
        .await;
    }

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

    pub(crate) async fn announce_approval(&self, daemon: &dyn Daemon, request: &ApprovalRequest) {
        let told = match &request.decider {
            Some(decider) => {
                let kind = AlertKind::ApprovalRequested;
                self.tell_space(daemon, decider, kind, request.routed_message())
                    .await
            }
            None => false,
        };
        if !told {
            if request.decider.is_some() {
                self.release_to_user(request).await;
            }
            self.ask_user(daemon, request).await;
        }
    }

    /// [`super::release_decided_by`] released `released` in the transaction
    /// that ended their decider.
    pub async fn pass_on_released(&self, daemon: &dyn Daemon, released: &Released) {
        let above = &released.above;
        for request in &released.requests {
            (self.pass_on(daemon, request, PassedFrom::Released { above })).await;
        }
    }

    pub(super) async fn pass_on(
        &self,
        daemon: &dyn Daemon,
        request: &ApprovalRequest,
        from: PassedFrom<'_>,
    ) {
        let passed = async {
            let _claim = self.claim_announcement(&request.key).await?;
            let (_, follow_ups) = self.route_among(daemon, request, from, false).await?;
            self.follow_up(daemon, follow_ups).await;
            anyhow::Ok(())
        };
        let Err(error) = passed.await else {
            return;
        };
        log!(
            "approval {} not passed on: {error:#}",
            request.number.approval()
        );
        self.release_to_user(request).await;
        let held = ApprovalRequest {
            decider: None,
            ..request.clone()
        };
        if let Some((stored, _claim)) = self.claim_routed(&held).await {
            self.ask_user(daemon, &stored).await;
        }
    }

    /// Reads `routed` again under the claim a withdrawal waits for. None once
    /// it was withdrawn, decided or routed elsewhere meanwhile.
    async fn claim_routed(&self, routed: &ApprovalRequest) -> Option<(ApprovalRequest, Claim)> {
        let number = routed.number;
        let claim = match self.claim_announcement(&routed.key).await {
            Ok(claim) => claim,
            Err(error) => {
                log!(
                    "approval {number} not announced: {error:#}",
                    number = number.approval()
                );
                return None;
            }
        };
        match self.approval_by_key(&routed.key).await {
            Ok(Some(stored))
                if stored.status == DecisionStatus::Pending && stored.decider == routed.decider =>
            {
                Some((stored, claim))
            }
            Ok(_) => None,
            Err(error) => {
                log!(
                    "approval {number} not rechecked: {error:#}",
                    number = number.approval()
                );
                None
            }
        }
    }

    /// Announcement and withdrawal share this claim, so a request is never
    /// announced after its withdrawal.
    pub(super) async fn claim_announcement(&self, key: &str) -> Result<Claim> {
        let wanted = Wanted::exclusive(ClaimKind::Announcement, [key]);
        self.claims.take(wanted).await
    }

    async fn release_to_user(&self, request: &ApprovalRequest) {
        let (key, decider) = (request.key.clone(), request.decider.clone());
        let released = self
            .store
            .write(move |tx| give_back(tx, &key, decider.as_ref()))
            .await;
        if let Err(error) = released {
            log!(
                "approval {} not given back: {error:#}",
                request.number.approval()
            );
        }
    }

    pub(super) async fn ask_user(&self, daemon: &dyn Daemon, request: &ApprovalRequest) {
        let about = About {
            name: request.space.clone(),
            id: Some(request.space_id.clone()),
            subject: Some(request.key.clone()),
        };
        self.notify_about(
            daemon,
            about,
            AlertKind::ApprovalRequested,
            request.notification(),
        )
        .await;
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
