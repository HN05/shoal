//! Routing a request to the party that decides it, passing it on, and
//! recording that party's decision.
use crate::{Coordination, daemon::Daemon};
use anyhow::{Context, Result, bail, ensure};
use shoal_daemon_base::callers::reach::Question;
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_store::transitions::Transition;
use shoal_store::tree::TrackedAgents;
use shoal_store::{Read, Write};
use std::sync::Arc;

use super::{
    ApprovalRequest, ApprovalRequestExt, DecisionStatus, Specification, Target, proposals, row,
    row::Selected, store::by_key,
};
use crate::{
    config::permissions::{PermissionKey, Permissions},
    coordinators::{deciders, parties_above, parties_from},
    daemon::Records,
    events::{self, EventKind},
    follow_ups::{FollowUp, FollowUps},
    item_numbers::ItemNumber,
    log,
    scope::{Caller, Requester},
};
use shoal_protocol::space_names::SpaceSelector;

/// The permissions a coordinator needs as `direct` to decide `request` so:
/// to approve it, those that govern it; to deny an issue proposal for
/// another repository as a duplicate of an issue there, which comments on
/// that issue, `issue_other_repositories`.
fn needed(
    request: &ApprovalRequest,
    approve: bool,
    details: &proposals::ProposalDecision,
) -> Vec<PermissionKey> {
    if approve {
        return request.governing();
    }
    let elsewhere = (request.proposed_issue()).is_some_and(|issue| issue.repository.is_some());
    match &details.duplicate_of {
        Some(proposals::Duplicate::Issue(_)) if elsewhere => {
            vec![PermissionKey::IssueOtherRepositories]
        }
        _ => Vec::new(),
    }
}

/// Whether the workspace holds an approved grant for the same target and
/// settings as `request`, which lets its agent decide the request for the
/// workspaces below it.
fn holds_grant(read: &Read<'_>, workspace: &SpaceId, request: &ApprovalRequest) -> Result<bool> {
    let candidates = Selected::of_space(read.state(), workspace)
        .filter(|candidate| *candidate.target() == request.target)
        .requests(read)?;
    Ok(candidates.iter().any(|grant| {
        grant.status == DecisionStatus::Approved
            && grant.specification == request.specification
            && grant.lifetime == request.lifetime
    }))
}

/// Whether the coordinating agent of `workspace` may approve `request` as
/// far as grants go: one that needs no grant, one its permissions decide
/// instead, or one it holds a grant for.
fn may_decide(read: &Read<'_>, workspace: &SpaceId, request: &ApprovalRequest) -> Result<bool> {
    Ok(!request.target.needs_grant()
        || !request.governing().is_empty()
        || holds_grant(read, workspace, request)?)
}

/// Give the pending request stored under `key` to `decider`, the party a
/// routing found. Without `from` this is its first routing, which a routed
/// request keeps; with `from`, the party that holds it passes it on.
pub(super) fn route(
    tx: &Write<'_>,
    key: &str,
    decider: &SpaceId,
    from: Option<&SpaceId>,
) -> Result<(ApprovalRequest, FollowUps)> {
    let mut request = by_key(&tx.read(), key)?.context("the approval request no longer exists")?;
    ensure!(
        request.status == DecisionStatus::Pending,
        "approval request {} is already decided",
        request.number.approval()
    );
    match from {
        None if request.routed => return Ok(announced(request)),
        None => {}
        Some(from) => ensure!(
            SpaceId::or_root(request.decider.as_ref()) == *from,
            "approval request {} is no longer this space's to decide",
            request.number.approval()
        ),
    }
    request.decider = decider.clone().unless_root();
    request.routed = true;
    row::write(tx, &request)?;
    Ok(announced(request))
}

/// `request`, routed, with what follows: its decider hears of it.
fn announced(request: ApprovalRequest) -> (ApprovalRequest, FollowUps) {
    let follow_ups = FollowUps::call(FollowUp::AnnounceApproval(Box::new(request.clone())));
    (request, follow_ups)
}

/// The pending requests the spaces `leaving` decide for spaces that stay.
fn decided_for_staying(db: &Read<'_>, leaving: &[SpaceId]) -> Result<Vec<ApprovalRequest>> {
    let mut staying = Vec::new();
    for decider in leaving {
        for request in super::store::list_decided(db, decider)? {
            if request.status == DecisionStatus::Pending && !leaving.contains(&request.space_id) {
                staying.push(request);
            }
        }
    }
    Ok(staying)
}

/// Where a routing walks for the parties that may decide a request, from
/// `start` up, then on to `elsewhere`, the parties on the machines above,
/// and space 0.
struct Walk {
    start: Start,
    elsewhere: Vec<SpaceId>,
}

/// Where a walk for a request's decider starts.
enum Start {
    /// At the space that made it.
    Requester(SpaceId),
    /// Above its decider, which passes it up.
    Above(SpaceId),
    /// Above the space that made it, whose agent made it whatever became of
    /// that agent since, past `leaving`, its decider, which leaves the tree
    /// above that space.
    PastLeaving {
        requester: SpaceId,
        leaving: SpaceId,
    },
    /// At the party that was above its decider as that decider ended,
    /// counting that party.
    From(SpaceId),
}

impl Walk {
    fn of(request: &ApprovalRequest, from: PassedFrom<'_>, elsewhere: Vec<SpaceId>) -> Self {
        let requester = request.space_id.clone();
        let start = match from {
            PassedFrom::Nobody => Start::Requester(requester),
            PassedFrom::Decider(decider) => Start::Above(decider.clone()),
            PassedFrom::Leaving(decider) => Start::PastLeaving {
                requester,
                leaving: decider.clone(),
            },
            PassedFrom::Released { above } => Start::From(above.clone()),
        };
        Self { start, elsewhere }
    }

    /// The parties, nearest first, with the spaces here that have one of
    /// `agents`. Space 0 ends them.
    fn parties(&self, db: &shoal_store::Read<'_>, agents: &TrackedAgents) -> Result<Vec<SpaceId>> {
        let elsewhere = self.elsewhere.clone();
        Ok(match &self.start {
            Start::Requester(requester) => deciders(db, requester, agents, elsewhere)?,
            Start::Above(decider) => parties_above(db, decider, agents, elsewhere)?,
            Start::PastLeaving { requester, leaving } => {
                let mut parties = parties_above(db, requester, agents, elsewhere)?;
                parties.retain(|party| party != leaving);
                parties
            }
            Start::From(above) => parties_from(db, above, agents, elsewhere)?,
        })
    }
}

/// Whom a routing passes a request on from, which decides where its walk
/// for a decider starts.
#[derive(Debug, Clone, Copy)]
pub(super) enum PassedFrom<'a> {
    /// No one: its first routing, from the space that made it.
    Nobody,
    /// Its decider, which passes it up, past itself.
    Decider(&'a SpaceId),
    /// Its decider, which leaves the tree above the space that made it, so
    /// the walk goes from that space up, past the decider.
    Leaving(&'a SpaceId),
    /// Space 0, which holds it since its decider ended, so the walk goes on
    /// from `above`, the party that was above that decider.
    Released { above: &'a SpaceId },
}

impl<'a> PassedFrom<'a> {
    /// The party that holds the request as it passes on; none on its
    /// first routing.
    fn holder(self) -> Option<SpaceId> {
        match self {
            Self::Nobody => None,
            Self::Decider(decider) | Self::Leaving(decider) => Some(decider.clone()),
            Self::Released { .. } => Some(SpaceId::root()),
        }
    }

    /// Where the walk for a decider of `request` starts.
    fn start(self, request: &'a ApprovalRequest) -> &'a SpaceId {
        match self {
            Self::Decider(decider) | Self::Released { above: decider } => decider,
            Self::Nobody | Self::Leaving(_) => &request.space_id,
        }
    }
}

/// The ID and name of the space `selector` names: one here, or `caller`'s
/// own where another machine vouches for it, by its ID.
async fn acting_space(
    daemon: &dyn Daemon,
    caller: &Caller,
    selector: &SpaceSelector,
) -> Result<(SpaceId, String)> {
    if caller.names_vouched_own(selector) {
        return Ok((caller.space_id.clone(), caller.space_id.to_string()));
    }
    let space = daemon.spaces().space(selector).await?;
    Ok((space.id, space.name.to_string()))
}

/// A decided request; `new` is false when the decision repeats the recorded one.
pub struct Decision {
    pub request: ApprovalRequest,
    pub new: bool,
    /// A new decision reaches the space that made the request.
    pub follow_ups: FollowUps,
}

/// Record a decision on the pending request stored under `key`; repeating the
/// same decision is a no-op.
pub fn decide(tx: &Write<'_>, key: &str, approve: bool) -> Result<Decision> {
    let gone = "the approval request no longer exists";
    let mut request = by_key(&tx.read(), key)?.context(gone)?;
    shoal_store::require_ready_space(&tx.state(), &request.space_id)?;
    let number = request.number;
    let status = if approve {
        DecisionStatus::Approved
    } else {
        DecisionStatus::Denied
    };
    match row::transition(tx, &request.key, &[DecisionStatus::Pending], status)? {
        Transition::Moved => {
            request.status = status;
            request.decided_at = Some(crate::time::UnixTime::now());
            row::write(tx, &request)?;
            events::record_approval(tx, EventKind::ApprovalDecided, &request)?;
            let told = FollowUp::TellRequester(Box::new(request.clone()));
            Ok(Decision {
                request,
                new: true,
                follow_ups: FollowUps::call(told),
            })
        }
        Transition::Stale(current) if current == status => Ok(Decision {
            request,
            new: false,
            follow_ups: FollowUps::default(),
        }),
        Transition::Stale(current @ (DecisionStatus::Outdated | DecisionStatus::Withdrawn)) => {
            bail!(
                "approval request {number} is {current}: it no longer applies",
                number = number.approval()
            )
        }
        Transition::Stale(current) => bail!(
            "approval request {number} is already {current}",
            number = number.approval()
        ),
        Transition::Gone => bail!(gone),
    }
}

/// [`decide`], placing the hold an approved hold request asks for in the
/// same transaction unless a removal reserves its space; the request, with
/// what follows.
fn decide_and_place(
    tx: &Write<'_>,
    key: &str,
    approve: bool,
    outside: &dyn Records,
) -> Result<(ApprovalRequest, FollowUps)> {
    let decision = decide(tx, key, approve)?;
    if decision.new
        && decision.request.status == DecisionStatus::Approved
        && matches!(decision.request.target, Target::Hold(_))
    {
        outside
            .spaces()
            .place_approved_hold(tx, &decision.request)?;
    }
    Ok((decision.request, decision.follow_ups))
}

/// Check what carrying out the approval of `request` needs before the
/// decision is recorded, and hold it until then: a merge's branch must not
/// have moved on, and approving a hold guards its space as placing the hold
/// does. A denial carries nothing out.
async fn prepare_carrying_out(
    daemon: &dyn Daemon,
    request: &ApprovalRequest,
    approve: bool,
) -> Result<Option<Box<dyn Send>>> {
    if !approve {
        return Ok(None);
    }
    match &request.target {
        Target::Merge => (daemon.merges().ensure_current(request).await).map(|()| None),
        Target::Hold(_) => (daemon.holds().approval_guard(request).await).map(Some),
        _ => Ok(None),
    }
}

impl Coordination {
    /// Decide request `number` as `caller`: a scoped process whose `decide`
    /// permission is `direct` decides a request of a space below its own as
    /// the user does, in the daemon's environment, though one a permission
    /// governs only where it holds that permission at `direct` too; any
    /// other decides only what was routed to its space, as
    /// [`Self::decide_routed_approval`] allows.
    #[expect(
        clippy::too_many_arguments,
        reason = "what the request decides, beside the daemon"
    )]
    pub async fn decide_approval_as(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        number: ItemNumber,
        approve: bool,
        shown: Option<ApprovalRequest>,
        details: proposals::ProposalDecision,
        env: Option<std::collections::BTreeMap<String, String>>,
    ) -> Result<ApprovalRequest> {
        if caller.decides_every_request() {
            return (self.decide_approval(daemon, number, approve, shown, details, env)).await;
        }
        let request = self.show_approval(number).await?;
        if self.decides_as_user(daemon, caller, &request).await? {
            let needed = needed(&request, approve, &details);
            (self.ensure_permitted(daemon, caller, &request, &needed)).await?;
            self.decide_approval(daemon, number, approve, shown, details, None)
                .await
        } else {
            self.decide_routed_approval(daemon, caller, number, approve, shown, details)
                .await
        }
    }

    /// Whether `caller` decides `request` as the user does: a request of a
    /// space its scope reaches below its own, where its `decide` permission,
    /// resolved in the repository of the request's action, is `direct`.
    pub async fn decides_as_user(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        request: &ApprovalRequest,
    ) -> Result<bool> {
        if request.space_id == caller.space_id
            || request.space_removed
            || !self
                .reaches(daemon, caller, &request.space_id, Question::Control)
                .await?
        {
            return Ok(false);
        }
        let repository = self.request_repository(daemon, request).await?;
        let permissions = (self.caller_permissions(daemon, caller, repository.as_ref())).await?;
        Ok(permissions.acting(PermissionKey::Decide) == crate::config::permissions::Acting::Direct)
    }

    /// Whether `caller` may approve or deny `request`, as the daemon checks
    /// a decision: none where it changes nothing, else any request where it
    /// decides every one, or one routed to its space or one it decides as
    /// the user does. Approving one may still need a permission or a grant.
    pub async fn decides_approval(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        request: &ApprovalRequest,
    ) -> Result<bool> {
        if !caller.changes_anything() {
            return Ok(false);
        }
        Ok(caller.decides_every_request()
            || request.decider.as_ref() == Some(&caller.space_id)
            || self.decides_as_user(daemon, caller, request).await?)
    }

    /// Mark each pending request of `requests` that `caller` decides.
    pub async fn mark_decidable(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        requests: &mut [ApprovalRequest],
    ) -> Result<()> {
        for request in requests {
            request.decidable = request.status == DecisionStatus::Pending
                && self.decides_approval(daemon, caller, request).await?;
        }
        Ok(())
    }

    /// Record the decision and tell the requesting workspace's agents about a
    /// new one. With `shown`, the request the user was shown, a later request
    /// reusing its number is refused. Only proposals take `details`; an
    /// approved push runs in `env`.
    pub async fn decide_approval(
        &self,
        daemon: &dyn Daemon,
        number: ItemNumber,
        approve: bool,
        shown: Option<ApprovalRequest>,
        details: proposals::ProposalDecision,
        env: Option<std::collections::BTreeMap<String, String>>,
    ) -> Result<ApprovalRequest> {
        let request = self.show_approval(number).await?;
        crate::refusal::ensure_unchanged(
            shown.is_none_or(|shown| request.is_same(&shown)),
            format_args!("approval request {number}", number = number.approval()),
        )?;
        if request.target.is_proposal() {
            return (daemon
                .links()
                .decide_proposal(request, approve, details, env, None))
            .await;
        }
        ensure!(
            details == proposals::ProposalDecision::default(),
            "only issue and PR proposals take a title, body, reason or duplicate"
        );
        let (request, follow_ups) = self.record_decision(daemon, request, approve).await?;
        self.follow_up(daemon, follow_ups).await;
        Ok(request)
    }

    /// Record the decision of `coordinator`, the coordinating agent's
    /// process, on a request routed to its space, rechecking with the
    /// decision that the request is still its to decide. It approves what a
    /// permission governs where its own permission is `direct`, with a
    /// proposal's edits, and anything else only while it holds a grant for
    /// it; otherwise it denies the request, with a reason or as a duplicate,
    /// or passes it up.
    pub async fn decide_routed_approval(
        &self,
        daemon: &dyn Daemon,
        coordinator: &Caller,
        number: ItemNumber,
        approve: bool,
        shown: Option<ApprovalRequest>,
        details: proposals::ProposalDecision,
    ) -> Result<ApprovalRequest> {
        let request = self.show_approval(number).await?;
        crate::refusal::ensure_unchanged(
            shown.is_none_or(|shown| request.is_same(&shown)),
            format_args!("approval request {number}", number = number.approval()),
        )?;
        let needed = needed(&request, approve, &details);
        self.ensure_permitted(daemon, coordinator, &request, &needed)
            .await?;
        if let Some(proposals::Duplicate::Approval(original)) = &details.duplicate_of {
            self.ensure_reaches_proposal(daemon, coordinator, *original)
                .await?;
        }
        if request.target.is_proposal() {
            return daemon
                .links()
                .decide_proposal(request, approve, details, None, Some(&coordinator.space_id))
                .await;
        }
        ensure!(
            details == proposals::ProposalDecision::default(),
            "only issue and PR proposals take a title, body, reason or duplicate"
        );
        let (request, follow_ups) = self
            .record_routed_decision(daemon, &coordinator.space_id, &request, approve)
            .await?;
        self.follow_up(daemon, follow_ups).await;
        Ok(request)
    }

    /// Refuse `coordinator`'s decision on `request` unless its effective
    /// permission is `direct` for each of `keys`, resolved in the repository
    /// of the request's action.
    async fn ensure_permitted(
        &self,
        daemon: &dyn Daemon,
        coordinator: &Caller,
        request: &ApprovalRequest,
        keys: &[PermissionKey],
    ) -> Result<()> {
        if keys.is_empty() {
            return Ok(());
        }
        let repository = self.request_repository(daemon, request).await?;
        let permissions = self
            .caller_permissions(daemon, coordinator, repository.as_ref())
            .await?;
        if let Some(withheld) = permissions.withheld(keys) {
            let id = request.number;
            bail!(
                "approval {id}: {withheld}; deny it or pass it up with shoal approvals --escalate {id}",
                id = id.approval()
            );
        }
        Ok(())
    }

    /// The repository `request`'s action is in: a proposed issue's, the
    /// one an action names, else that of the space that made it.
    async fn request_repository(
        &self,
        daemon: &dyn Daemon,
        request: &ApprovalRequest,
    ) -> Result<Option<RepositoryId>> {
        let named = match &request.specification {
            Specification::Action(action) => action.repository.as_ref(),
            _ => request.repository_id.as_ref(),
        };
        Ok(match named {
            Some(repository) => Some(repository.clone()),
            None => (daemon.spaces().space_by_id(&request.space_id).await?)
                .repository_id()
                .cloned()
                .as_ref()
                .cloned(),
        })
    }

    /// Refuse `coordinator`'s marking a proposal a duplicate of proposal
    /// `number` unless its scope reaches the space that made it, since the
    /// finding changes that proposal.
    async fn ensure_reaches_proposal(
        &self,
        daemon: &dyn Daemon,
        coordinator: &Caller,
        number: ItemNumber,
    ) -> Result<()> {
        let original = self.show_approval(number).await?;
        ensure!(
            self.reaches(daemon, coordinator, &original.space_id, Question::Control)
                .await?,
            "approval request {number} is not this space's or below it; deny the duplicate with --reason or pass it up",
            number = number.approval()
        );
        Ok(())
    }

    /// Decide `request` for `coordinator` in one transaction with the checks
    /// that it decides it and, to approve one a grant governs, holds a grant
    /// for it.
    async fn record_routed_decision(
        &self,
        daemon: &dyn Daemon,
        coordinator: &SpaceId,
        request: &ApprovalRequest,
        approve: bool,
    ) -> Result<(ApprovalRequest, FollowUps)> {
        let _held = prepare_carrying_out(daemon, request, approve).await?;
        let request = request.clone();
        let (coordinator, key, id) = (coordinator.to_owned(), request.key.clone(), request.number);
        let _guard = self.gates.lock_simulators().await;
        let outside = self.records.clone();
        self.store
            .write(move |tx| {
                let stored = by_key(&tx.read(), &key)?.context("the approval request no longer exists")?;
                ensure!(
                    stored.decider.as_ref() == Some(&coordinator),
                    "approval request {id} is not routed to this space", id = id.approval()
                );
                crate::refusal::ensure_unchanged(
                    stored.is_same(&request),
                    format_args!("approval request {id}", id = id.approval()),
                )?;
                ensure!(
                    !approve || may_decide(&tx.read(), &coordinator, &stored)?,
                    "approval {id}: this space holds no grant for {}; deny it or pass it up with shoal approvals --escalate {id}",
                    stored.subject(), id = id.approval()
                );
                decide_and_place(tx, &key, approve, &*outside)
            })
            .await
    }

    /// Decide the stored `request` the user chose; later requests reusing its
    /// number are not affected.
    async fn record_decision(
        &self,
        daemon: &dyn Daemon,
        request: ApprovalRequest,
        approve: bool,
    ) -> Result<(ApprovalRequest, FollowUps)> {
        let _held = prepare_carrying_out(daemon, &request, approve).await?;
        let key = request.key;
        // Simulator allocation checks approval and mutates devices in separate
        // transactions under this gate; a decision must not land between them.
        let _guard = self.gates.lock_simulators().await;
        let outside = self.records.clone();
        self.store
            .write(move |tx| decide_and_place(tx, &key, approve, &*outside))
            .await
    }

    /// Tell whoever decides a pending request about it: the gate, when the
    /// requesting space's permissions give it the request, else the space
    /// directly above its workspace, a parent workspace with an agent or the
    /// chat that opened it, or else the user. A request is routed once;
    /// repeating it tells its decider again.
    pub async fn notify_approval(&self, daemon: &dyn Daemon, request: &ApprovalRequest) {
        let _claim = match self.claim_announcement(&request.key).await {
            Ok(claim) => claim,
            Err(error) => {
                log!(
                    "approval {} not announced: {error:#}",
                    request.number.approval()
                );
                return;
            }
        };
        // It may have been withdrawn or decided since it was requested.
        let request = match self.approval_by_key(&request.key).await {
            Ok(Some(stored)) if stored.status == DecisionStatus::Pending => stored,
            Ok(_) => return,
            Err(error) => {
                log!(
                    "approval {} not rechecked: {error:#}",
                    request.number.approval()
                );
                request.clone()
            }
        };
        let request = &request;
        match daemon.gate().give_gate(request).await {
            Ok(true) => return,
            Ok(false) => {}
            Err(error) => log!(
                "approval {} not given to the gate: {error:#}",
                request.number.approval()
            ),
        }
        let routed = match request.routed {
            true => Ok(announced(request.clone())),
            false => (self.route_among(daemon, request, PassedFrom::Nobody, false)).await,
        };
        match routed {
            Ok((_, follow_ups)) => self.follow_up(daemon, follow_ups).await,
            Err(error) => {
                log!(
                    "approval {} not routed: {error:#}",
                    request.number.approval()
                );
                self.ask_user(daemon, request).await;
            }
        }
    }

    /// Pass the request the space `space` decides on to the next party above
    /// it that may decide it, for `caller`. With `shown`, a later request reusing
    /// its number is refused.
    pub async fn escalate_approval(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        space: &SpaceSelector,
        number: ItemNumber,
        shown: Option<ApprovalRequest>,
    ) -> Result<ApprovalRequest> {
        let (decider, name) = acting_space(daemon, caller, space).await?;
        let request = self.show_approval(number).await?;
        crate::refusal::ensure_unchanged(
            shown.is_none_or(|shown| request.is_same(&shown)),
            format_args!("approval request {number}", number = number.approval()),
        )?;
        ensure!(
            request.decider.as_ref() == Some(&decider),
            "approval request {number} is not {name}'s to decide",
            number = number.approval()
        );
        let _claim = self.claim_announcement(&request.key).await?;
        let from = PassedFrom::Decider(&decider);
        let (routed, follow_ups) = self.route_among(daemon, &request, from, false).await?;
        self.follow_up(daemon, follow_ups).await;
        // A decider that could not be told gave the request to space 0. Its
        // key, unlike its number, never names another request.
        Ok(self.approval_by_key(&routed.key).await?.unwrap_or(routed))
    }

    /// Pass the pending requests the spaces `leaving` decide for spaces
    /// that stay on to the nearest party now above each requester that may
    /// decide it, as those spaces leave the tree above them.
    pub async fn pass_on_from(&self, daemon: &dyn Daemon, leaving: &[SpaceId]) -> Result<()> {
        let owned = leaving.to_vec();
        let staying = self
            .store
            .read(move |db| decided_for_staying(db, &owned))
            .await?;
        for request in &staying {
            if let Some(decider) = &request.decider {
                (self.pass_on(daemon, request, PassedFrom::Leaving(decider))).await;
            }
        }
        Ok(())
    }

    /// Pass `request` past its decider on another machine, which went
    /// offline for too long, lost its agent or is gone, to the next party
    /// above with an agent on a connected machine that may decide it, and
    /// tell whoever decides it now.
    pub async fn pass_past_decider(
        &self,
        daemon: &dyn Daemon,
        request: &ApprovalRequest,
    ) -> Result<()> {
        let Some(decider) = request.decider.clone() else {
            return Ok(());
        };
        let _claim = self.claim_announcement(&request.key).await?;
        let from = PassedFrom::Decider(&decider);
        let (_, follow_ups) = self.route_among(daemon, request, from, true).await?;
        self.follow_up(daemon, follow_ups).await;
        Ok(())
    }

    /// Route `request` to the nearest party that may decide it as `from`
    /// passes it on, on this machine or the machines above it, only those
    /// connected when `online`; the routed request, and what follows.
    pub(super) async fn route_among(
        &self,
        daemon: &dyn Daemon,
        request: &ApprovalRequest,
        from: PassedFrom<'_>,
        online: bool,
    ) -> Result<(ApprovalRequest, FollowUps)> {
        let elsewhere = (self.parties_elsewhere(daemon, request, from, online)).await;
        let walk = Arc::new(Walk::of(request, from, elsewhere));
        let (agents, read) = (daemon.agents().tracked_agents().await, walk.clone());
        let parties = self.store.read(move |db| read.parties(db, &agents)).await?;
        let decider = self.nearest_holder(daemon, request, parties).await?;
        // The tree and its agents may have moved on while the permissions
        // were read, as when the decider's chat stopped and released its
        // requests, so the write walks again. A refusal leaves the request
        // with the party that holds it.
        let (key, holder) = (request.key.clone(), from.holder());
        let agents = daemon.agents().tracked_agents().await;
        let number = request.number;
        self.store
            .write(move |tx| {
                ensure!(
                    walk.parties(&tx.read(), &agents)?.contains(&decider),
                    "approval request {number}: its decider left the spaces above it meanwhile",
                    number = number.approval()
                );
                route(tx, &key, &decider, holder.as_ref())
            })
            .await
    }

    /// The parties with an agent on other machines that may decide `request`
    /// as `from` passes it on, nearest first, only those connected when
    /// `online`: above where its walk starts, or from there for a released
    /// request whose walk starts at a party another machine runs.
    async fn parties_elsewhere(
        &self,
        daemon: &dyn Daemon,
        request: &ApprovalRequest,
        from: PassedFrom<'_>,
        online: bool,
    ) -> Vec<SpaceId> {
        let hub = daemon.hub();
        match from {
            PassedFrom::Released { above } if hub.runs_elsewhere(above).await => {
                hub.deciders_from_elsewhere(above, online).await
            }
            _ => hub.deciders_elsewhere(from.start(request), online).await,
        }
    }

    /// The nearest of `parties` that may decide `request`, by the
    /// permissions each holds. Space 0, which ends them, holds every key at
    /// `direct`.
    async fn nearest_holder(
        &self,
        daemon: &dyn Daemon,
        request: &ApprovalRequest,
        parties: Vec<SpaceId>,
    ) -> Result<SpaceId> {
        let keys = request.governing();
        let holding = match keys.is_empty() {
            true => parties.into_iter().map(|party| (party, None)).collect(),
            false => self.parties_permissions(daemon, request, parties).await?,
        };
        first_holder(holding, &keys).with_context(|| {
            format!(
                "no party above may decide approval request {}",
                request.number.approval()
            )
        })
    }

    /// Each of `parties` with the permissions it holds for `request`'s
    /// action.
    async fn parties_permissions(
        &self,
        daemon: &dyn Daemon,
        request: &ApprovalRequest,
        parties: Vec<SpaceId>,
    ) -> Result<Vec<(SpaceId, Option<Permissions>)>> {
        let repository = self.request_repository(daemon, request).await?;
        let mut holding = Vec::with_capacity(parties.len());
        for party in parties {
            let permissions = (self.party_permissions(daemon, &party, repository.as_ref())).await?;
            holding.push((party, permissions));
        }
        Ok(holding)
    }

    /// The permissions of the party `id` for an action in `repository`:
    /// its own here, or those its machine reports when another machine runs
    /// it, none where that machine reports none.
    async fn party_permissions(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        repository: Option<&RepositoryId>,
    ) -> Result<Option<Permissions>> {
        match daemon.hub().runs_elsewhere(id).await {
            true => {
                (daemon.hub())
                    .space_permissions_elsewhere(id, repository)
                    .await
            }
            false => (self.space_permissions(daemon, id, repository).await).map(Some),
        }
    }
}

/// The first of `parties`, nearest first with the permissions each holds,
/// that may decide a request `keys` govern: one that holds each of them at
/// `direct`, or the first when no key governs it.
fn first_holder(
    parties: Vec<(SpaceId, Option<Permissions>)>,
    keys: &[PermissionKey],
) -> Option<SpaceId> {
    let holds = |permissions: Option<Permissions>| {
        keys.is_empty()
            || permissions.is_some_and(|permissions| permissions.withheld(keys).is_none())
    };
    (parties.into_iter())
        .find(|(_, permissions)| holds(*permissions))
        .map(|(party, _)| party)
}

#[cfg(test)]
mod tests;
