use crate::{Coordination, daemon::Daemon};
use anyhow::{Context, Result, bail, ensure};
use shoal_daemon_base::callers::reach::Question;
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_store::transitions::Transition;
use shoal_store::tree::TrackedAgents;
use shoal_store::{Read, Write};
use std::sync::Arc;

use super::{
    ApprovalRequest, ApprovalRequestExt, DecisionStatus, Specification, Target, grants, notices,
    proposals, row, store::by_key,
};
use crate::{
    config::permissions::{PermissionKey, Permissions},
    coordinators::{deciders, parties_above, parties_from},
    daemon::Records,
    events::{self, EventKind},
    follow_ups::FollowUps,
    item_numbers::ItemNumber,
    log,
    scope::{Caller, Requester},
};
use shoal_protocol::space_names::SpaceSelector;

/// Denying an issue proposal as a duplicate of an issue in another
/// repository comments on that issue, so it needs `issue_other_repositories`.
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

/// Route the request `key` to `decider` and announce it there. `from`
/// names the party that passes it on, which must still hold it. Without
/// one, a request routed already is announced again where it waits.
/// `acting` names the party that acted for the requester, which the first
/// routing records.
pub(super) fn route(
    tx: &Write<'_>,
    records: &dyn Records,
    key: &str,
    decider: &SpaceId,
    from: Option<&SpaceId>,
    acting: Option<SpaceId>,
) -> Result<(ApprovalRequest, FollowUps)> {
    let mut request = by_key(&tx.read(), key)?.context("the approval request no longer exists")?;
    ensure!(
        request.status == DecisionStatus::Pending,
        "approval request {} is already decided",
        request.number.approval()
    );
    match from {
        None if request.routed => return notices::announce(tx, records, request),
        None => {}
        Some(from) => ensure!(
            SpaceId::or_root(request.decider.as_ref()) == *from,
            "approval request {} is no longer this space's to decide",
            request.number.approval()
        ),
    }
    request.decider = decider.clone().unless_root();
    request.routed = true;
    request.passage.released_above = None;
    if acting.is_some() {
        request.passage.acting = acting;
    }
    row::write(tx, &request)?;
    notices::announce(tx, records, request)
}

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

struct Walk {
    start: Start,
    elsewhere: Vec<SpaceId>,
    acted: Option<SpaceId>,
}

/// The parties a walk found, nearest first, and the party that acts for a
/// requester the walk starts from.
struct Found {
    parties: Vec<SpaceId>,
    acting: Option<SpaceId>,
}

enum Start {
    Requester(SpaceId),
    Above(SpaceId),
    PastLeaving {
        requester: SpaceId,
        leaving: SpaceId,
    },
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
        let acted = request.passage.acting.clone();
        Self {
            start,
            elsewhere,
            acted,
        }
    }

    /// Nearest first, ending with space 0, without the party that acted
    /// for the requester.
    fn parties(&self, db: &shoal_store::Read<'_>, agents: &TrackedAgents) -> Result<Found> {
        let elsewhere = self.elsewhere.clone();
        let (mut parties, acting) = match &self.start {
            Start::Requester(requester) => {
                let found = deciders(db, requester, agents, elsewhere)?;
                (found.parties, found.acting)
            }
            Start::Above(decider) => (parties_above(db, decider, agents, elsewhere)?, None),
            Start::PastLeaving { requester, leaving } => {
                let mut parties = parties_above(db, requester, agents, elsewhere)?;
                parties.retain(|party| party != leaving);
                (parties, None)
            }
            Start::From(above) => (parties_from(db, above, agents, elsewhere)?, None),
        };
        parties.retain(|party| Some(party) != self.acted.as_ref());
        Ok(Found { parties, acting })
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) enum PassedFrom<'a> {
    Nobody,
    Decider(&'a SpaceId),
    Leaving(&'a SpaceId),
    Released { above: &'a SpaceId },
}

impl<'a> PassedFrom<'a> {
    /// Whether `stored` still waits where this pass-on takes it from.
    pub(super) fn holds(self, stored: &ApprovalRequest) -> bool {
        let held_there = match self {
            Self::Nobody => true,
            Self::Decider(decider) | Self::Leaving(decider) => {
                stored.decider.as_ref() == Some(decider)
            }
            Self::Released { above } => {
                stored.decider.is_none() && stored.passage.released_above.as_ref() == Some(above)
            }
        };
        stored.status == DecisionStatus::Pending && held_there
    }

    pub(super) fn holder(self) -> Option<SpaceId> {
        match self {
            Self::Nobody => None,
            Self::Decider(decider) | Self::Leaving(decider) => Some(decider.clone()),
            Self::Released { .. } => Some(SpaceId::root()),
        }
    }

    fn start(self, request: &'a ApprovalRequest) -> &'a SpaceId {
        match self {
            Self::Decider(decider) | Self::Released { above: decider } => decider,
            Self::Nobody | Self::Leaving(_) => &request.space_id,
        }
    }
}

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

/// `new` is false when the decision repeats the recorded one.
pub struct Decision {
    pub request: ApprovalRequest,
    pub new: bool,
    pub follow_ups: FollowUps,
}

pub fn decide(tx: &Write<'_>, records: &dyn Records, key: &str, approve: bool) -> Result<Decision> {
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
            let follow_ups = notices::tell_requester(tx, records, &request)?;
            Ok(Decision {
                request,
                new: true,
                follow_ups,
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

pub(super) fn decide_and_place(
    tx: &Write<'_>,
    key: &str,
    approve: bool,
    outside: &dyn Records,
) -> Result<(ApprovalRequest, FollowUps)> {
    let decision = decide(tx, outside, key, approve)?;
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

/// Holds what carrying out the approval needs until the decision is
/// recorded.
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

    async fn record_routed_decision(
        &self,
        daemon: &dyn Daemon,
        coordinator: &SpaceId,
        request: &ApprovalRequest,
        approve: bool,
    ) -> Result<(ApprovalRequest, FollowUps)> {
        let _held = prepare_carrying_out(daemon, request, approve).await?;
        let elsewhere = match approve {
            true => (self.grants_elsewhere(daemon, coordinator, request)).await?,
            false => Vec::new(),
        };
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
                    !approve || grants::may_decide(&tx.read(), &coordinator, &stored, &elsewhere)?,
                    "approval {id}: this space holds no grant for {}; deny it or pass it up with shoal approvals --escalate {id}",
                    stored.subject(), id = id.approval()
                );
                decide_and_place(tx, &key, approve, &*outside)
            })
            .await
    }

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
            true => self.announce_again(request).await,
            false => (self.route_among(daemon, request, PassedFrom::Nobody, false))
                .await
                .map(|(_, follow_ups)| follow_ups),
        };
        match routed {
            Ok(follow_ups) => self.follow_up(daemon, follow_ups).await,
            Err(error) => {
                log!(
                    "approval {} not routed: {error:#}",
                    request.number.approval()
                );
                (self.hand_back(daemon, request, request.decider.as_ref())).await;
            }
        }
    }

    async fn announce_again(&self, routed: &ApprovalRequest) -> Result<FollowUps> {
        let (routed, records) = (routed.clone(), self.records.clone());
        (self.store)
            .write(move |tx| notices::announce_again(tx, &*records, &routed))
            .await
    }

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
        Ok(routed)
    }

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

    /// Pass `request` on past its decider on another machine, which went
    /// offline or lost its agent, to the parties above it.
    pub async fn pass_past_decider(
        &self,
        daemon: &dyn Daemon,
        request: &ApprovalRequest,
    ) -> Result<()> {
        let Some(decider) = request.decider.clone() else {
            return Ok(());
        };
        (self.pass_past(daemon, request, PassedFrom::Decider(&decider))).await
    }

    /// Pass `request` on past its decider on another machine, which the
    /// hub no longer lists, so the walk goes up from the requester as past
    /// a decider that leaves.
    pub async fn pass_past_removed_decider(
        &self,
        daemon: &dyn Daemon,
        request: &ApprovalRequest,
    ) -> Result<()> {
        let Some(decider) = request.decider.clone() else {
            return Ok(());
        };
        (self.pass_past(daemon, request, PassedFrom::Leaving(&decider))).await
    }

    async fn pass_past(
        &self,
        daemon: &dyn Daemon,
        request: &ApprovalRequest,
        from: PassedFrom<'_>,
    ) -> Result<()> {
        let _claim = self.claim_announcement(&request.key).await?;
        let (_, follow_ups) = self.route_among(daemon, request, from, true).await?;
        self.follow_up(daemon, follow_ups).await;
        Ok(())
    }

    pub(super) async fn route_among(
        &self,
        daemon: &dyn Daemon,
        request: &ApprovalRequest,
        from: PassedFrom<'_>,
        online: bool,
    ) -> Result<(ApprovalRequest, FollowUps)> {
        let (elsewhere, unanswered) =
            match self.parties_elsewhere(daemon, request, from, online).await {
                Ok(parties) => (parties, None),
                Err(error) => (Vec::new(), Some(error)),
            };
        let walk = Arc::new(Walk::of(request, from, elsewhere));
        let (agents, read) = (daemon.agents().tracked_agents().await, walk.clone());
        let found = self.store.read(move |db| read.parties(db, &agents)).await?;
        let decider = self.nearest_holder(daemon, request, found.parties).await?;
        // The parties elsewhere come after this machine's, so only a walk
        // that ends at space 0 needs them.
        if let Some(error) = unanswered.filter(|_| decider.is_root()) {
            return Err(error.context("the parties above on other machines are unknown"));
        }
        // The tree and its agents may have moved on while the permissions
        // were read, as when the decider's chat stopped and released its
        // requests, so the write walks again. A refusal leaves the request
        // with the party that holds it.
        let (key, holder) = (request.key.clone(), from.holder());
        let agents = daemon.agents().tracked_agents().await;
        let (number, records) = (request.number, self.records.clone());
        self.store
            .write(move |tx| {
                let found = walk.parties(&tx.read(), &agents)?;
                ensure!(
                    found.parties.contains(&decider),
                    "approval request {number}: its decider left the spaces above it meanwhile",
                    number = number.approval()
                );
                route(tx, &*records, &key, &decider, holder.as_ref(), found.acting)
            })
            .await
    }

    /// A hub that cannot answer leaves a released request with what it
    /// found on this machine, since it keeps its record to pass on later.
    /// Other walks go by this machine's spaces.
    async fn parties_elsewhere(
        &self,
        daemon: &dyn Daemon,
        request: &ApprovalRequest,
        from: PassedFrom<'_>,
        online: bool,
    ) -> Result<Vec<SpaceId>> {
        let hub = daemon.hub();
        let found = match from {
            PassedFrom::Released { above } if hub.runs_elsewhere(above).await => {
                hub.deciders_from_elsewhere(above, online).await
            }
            _ => hub.deciders_elsewhere(from.start(request), online).await,
        };
        match (found, from) {
            (Err(error), PassedFrom::Released { .. }) => Err(error),
            (Err(error), _) => {
                log!(
                    "approval {} goes by this machine's spaces: {error:#}",
                    request.number.approval()
                );
                Ok(Vec::new())
            }
            (found, _) => found,
        }
    }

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
