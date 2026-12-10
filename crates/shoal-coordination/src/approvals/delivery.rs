//! Delivering requests and decisions: messages to the spaces that decide or
//! made a request, and notifications for the user.
use crate::{Coordination, daemon::Daemon};
use anyhow::Result;
use shoal_daemon_base::claims::{Claim, ClaimKind, Wanted};
use shoal_ids::space_ids::SpaceId;

use super::{
    ApprovalRequest, DecisionStatus, Released, routing::PassedFrom, store::give_back,
    text::RequestText,
};
use crate::{
    alerts::NewAlert,
    log,
    notifications::{About, AlertKind},
};

impl Coordination {
    /// Tell the decider of a withdrawn request that it needs no decision:
    /// the coordinating agent it was routed to, or else the user.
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

    /// Failure only logs; the decision stands.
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

    /// Queue Shoal's alert of `kind` for the agent of the space `id`, here
    /// or on another joined machine; false when it cannot be, which only
    /// logs.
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

    /// Message the request's decider, or notify the user when no space
    /// decides it or its decider cannot be told.
    pub(crate) async fn announce_approval(&self, daemon: &dyn Daemon, request: &ApprovalRequest) {
        let told = match &request.decider {
            Some(decider) => {
                let kind = AlertKind::ApprovalRequested;
                self.tell_space(daemon, decider, kind, request.routed_message())
                    .await
            }
            None => false,
        };
        // The user decides what no space could be told about.
        if !told {
            if request.decider.is_some() {
                self.release_to_user(request).await;
            }
            self.ask_user(daemon, request).await;
        }
    }

    /// Pass the `released` requests, which space 0 holds since their
    /// decider ended, was saved or was removed, such as a chat whose agent
    /// stopped, on to the nearest party above that may decide each, and
    /// tell it. [`super::release_decided_by`] released them in the same
    /// transaction that ended their decider. Space 0 keeps one it could not
    /// pass on, and the user hears of it.
    pub async fn pass_on_released(&self, daemon: &dyn Daemon, released: &Released) {
        let above = &released.above;
        for request in &released.requests {
            (self.pass_on(daemon, request, PassedFrom::Released { above })).await;
        }
    }

    /// Pass `request` on as `from` says, and tell its new decider. Space 0
    /// takes one that cannot pass on, such as one whose new decider left
    /// meanwhile, and the user hears of it.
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

    /// Claim the announcement of `routed`, and read it again under the
    /// claim, which a withdrawal waits for. None once it was withdrawn,
    /// decided or routed elsewhere meanwhile, which leaves it to whoever
    /// did that.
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

    /// Claim announcing the request `key` or withdrawing it, so a request is
    /// never announced after its withdrawal.
    pub(super) async fn claim_announcement(&self, key: &str) -> Result<Claim> {
        let wanted = Wanted::exclusive(ClaimKind::Announcement, [key]);
        self.claims.take(wanted).await
    }

    /// Give the request back to the user when its decider cannot be told,
    /// so it is the user's to decide and their inbox lists it.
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
}
