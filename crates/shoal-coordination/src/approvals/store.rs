use crate::{Coordination, daemon::Daemon};
use anyhow::{Context, Result, bail, ensure};
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_protocol::config::repo::Lifetime;
use shoal_store::transitions::Transition;
use shoal_store::{Read, Write};
use std::collections::BTreeSet;

use super::row::Selected;
use super::{
    ApprovalRequest, DecisionStatus, MERGE, ReasonRequired, Released, Target, notices, proposals,
    row,
};
use crate::{
    daemon::Records,
    events::{self, EventKind},
    follow_ups::{FollowUp, FollowUps},
    item_numbers::{self, ItemKind, ItemNumber},
    log,
    model::Space,
    notifications::{self, AlertKind},
};
use shoal_protocol::space_names::SpaceSelector;

pub fn by_key(read: &Read<'_>, key: &str) -> Result<Option<ApprovalRequest>> {
    row::by_key(read, key)
}

pub(super) fn list_decided(read: &Read<'_>, id: &SpaceId) -> Result<Vec<ApprovalRequest>> {
    Selected::decided_by(read.state(), id).requests(read)
}

pub fn pending_count(read: &Read<'_>, id: &SpaceId) -> Result<usize> {
    let pending = |request: &&ApprovalRequest| request.status == DecisionStatus::Pending;
    Ok(list_of_space(read, Some(id))?
        .iter()
        .filter(pending)
        .count())
}

pub fn waits_for_decision(read: &Read<'_>, id: &SpaceId) -> Result<bool> {
    let waiting =
        |request: &ApprovalRequest| request.active && request.status == DecisionStatus::Pending;
    Ok(list(read, Some(id))?.iter().any(waiting))
}

/// Runs in the transaction that ends, saves or removes the space, before a
/// removal takes the space above it from the tree. Each request records
/// where its walk for a new decider goes on, so that a daemon that starts
/// after a crash passes it on.
pub fn release_decided_by(tx: &Write<'_>, id: &SpaceId) -> Result<Released> {
    let above = shoal_store::parent_records::parent_id(&tx.state(), id)?;
    let mut requests = list_decided(&tx.read(), id)?;
    requests.retain(|request| request.status == DecisionStatus::Pending);
    for request in &mut requests {
        request.decider = None;
        request.passage.released_above = Some(above.clone());
        row::write(tx, request)?;
    }
    Ok(Released { above, requests })
}

/// The pending requests that a decider released and that have not
/// passed on since.
pub fn released(read: &Read<'_>) -> Result<Vec<ApprovalRequest>> {
    let mut requests = Selected::decided_by(read.state(), &SpaceId::root()).requests(read)?;
    requests.retain(|request| {
        request.status == DecisionStatus::Pending && request.passage.released_above.is_some()
    });
    Ok(requests)
}

pub fn drop_worktree_requests(tx: &Write<'_>, id: &SpaceId) -> Result<()> {
    let binding = Selected::of_space(&tx.state(), id)
        .filter(|request| !matches!(request.target(), Target::Action(_)))
        .map(|request| request.key().to_owned());
    for key in binding {
        row::remove(tx, &key)?;
    }
    Ok(())
}

pub fn by_number(read: &Read<'_>, number: ItemNumber) -> Result<Option<ApprovalRequest>> {
    row::by_number(read, number)
}

pub fn known(read: &Read<'_>, number: ItemNumber) -> Result<ApprovalRequest> {
    match by_number(read, number)? {
        Some(request) => Ok(request),
        None => Err(item_numbers::unknown(read, ItemKind::Approval, number)?),
    }
}

pub fn renumber(tx: &Write<'_>, id: &SpaceId, from: SpaceNumber, to: SpaceNumber) -> Result<()> {
    let state = tx.state();
    let made = Selected::of_space(&state, id).and(Selected::proposed_by(&state, id));
    let numbered = made
        .filter(|request| request.number().space == from)
        .map(|request| request.key().to_owned());
    for key in numbered {
        row::renumber(tx, &key, to)?;
    }
    Ok(())
}

/// Returns whether any moved. A live space's proposals keep its number,
/// which may be `from` once the removed space's were decided.
pub fn renumber_reserved(tx: &Write<'_>, from: SpaceNumber, to: SpaceNumber) -> Result<bool> {
    let mut renumbered = false;
    let reserved = Selected::every(&tx.state())
        .filter(|request| request.space_id().is_none() && request.number().space == from)
        .map(|request| (request.key().to_owned(), request.proposer_id().cloned()));
    for (key, proposer) in reserved {
        let Some(proposer) = proposer else {
            continue;
        };
        if !shoal_store::spaces::exists(&tx.state(), &proposer) {
            row::renumber(tx, &key, to)?;
            renumbered = true;
        }
    }
    Ok(renumbered)
}

pub fn list(read: &Read<'_>, owner: Option<&SpaceId>) -> Result<Vec<ApprovalRequest>> {
    let state = read.state();
    let selected = match owner {
        None => Selected::every(state),
        Some(id) => Selected::of_space(state, id).and(Selected::proposed_by(state, id)),
    };
    selected.requests(read)
}

pub fn oldest_for_user(
    read: &Read<'_>,
    id: &SpaceId,
    pushing: &dyn Fn(&str) -> bool,
) -> Result<Option<ApprovalRequest>> {
    let state = read.state();
    let pending = (Selected::of_space(state, id).and(Selected::proposed_by(state, id)))
        .filter(|request| request.status() == DecisionStatus::Pending)
        .requests(read)?;
    Ok(pending.into_iter().find(|request| {
        request.waits_for_user() && !request.operation.as_deref().is_some_and(pushing)
    }))
}

pub fn list_of_space(read: &Read<'_>, space: Option<&SpaceId>) -> Result<Vec<ApprovalRequest>> {
    let state = read.state();
    let selected = match space {
        None => Selected::every(state),
        Some(id) => Selected::of_space(state, id)
            .and(Selected::proposed_by(state, id))
            .and(Selected::decided_by(state, id)),
    };
    selected.requests(read)
}

pub fn current(
    read: &Read<'_>,
    owner: &SpaceId,
    target: &Target,
    name: &str,
) -> Result<Option<ApprovalRequest>> {
    row::current(read, owner, target, name)
}

/// The caller holds the allocation transaction (or simulator gate). The exact
/// specification includes effective policy, so a changed policy cannot reuse a grant.
pub fn check(tx: &Write<'_>, mut request: ApprovalRequest) -> Result<Option<ApprovalRequest>> {
    shoal_store::require_ready_space(&tx.state(), &request.space_id)?;
    let read = tx.read();
    if let Some(existing) = current(&read, &request.space_id, &request.target, &request.name)? {
        ensure!(
            existing.specification == request.specification
                && existing.lifetime == request.lifetime,
            "approval request settings changed; release the resource name before retrying"
        );
        ensure!(
            request.reason.is_empty() || request.reason == existing.reason,
            "approval request reason changed; release the resource name before retrying"
        );
        return Ok((existing.status != DecisionStatus::Approved).then_some(existing));
    }
    if reusable_grant(&read, &request)? {
        return Ok(None);
    }
    ensure!(!request.reason.trim().is_empty(), ReasonRequired);
    crate::validate::reason("approval", Some(&request.reason))?;
    ensure_asks(&tx.read(), &request.space_id)?;
    let space = shoal_store::space_records::name_of(&tx.state(), &request.space_id);
    request.space = Some(space.context("the space that asks is gone")?);
    request.key = uuid::Uuid::new_v4().to_string();
    request.number = item_numbers::next(&read, &request.space_id)?;
    row::insert(tx, &request)?;
    events::record_approval(tx, EventKind::ApprovalRequested, &request)?;
    Ok(Some(request))
}

/// The machine's own work runs with no permissions and asks no one for any.
pub(super) fn ensure_asks(db: &shoal_store::Read<'_>, id: &SpaceId) -> Result<()> {
    let above = shoal_store::tree::ancestors(db.state(), id);
    ensure!(
        !above.iter().any(|space| space.id.is_system()),
        "the machine's own work asks no one for approval: space {id} is below the system space"
    );
    Ok(())
}

fn reusable_grant(read: &Read<'_>, request: &ApprovalRequest) -> Result<bool> {
    // Released workspace grants remain candidates.
    let candidates = Selected::of_space(read.state(), &request.space_id)
        .filter(|candidate| *candidate.target() == request.target)
        .requests(read)?;
    Ok(candidates.iter().any(|r| {
        r.status == DecisionStatus::Approved
            && r.lifetime == Lifetime::Workspace
            && r.target == request.target
            && r.specification == request.specification
            && r.lifetime == request.lifetime
    }))
}

pub fn retire(tx: &Write<'_>, key: &str) -> Result<()> {
    let Some(request) = by_key(&tx.read(), key)? else {
        return Ok(());
    };
    let applies = [
        DecisionStatus::Pending,
        DecisionStatus::Approved,
        DecisionStatus::Denied,
    ];
    match close(tx, request, &applies, DecisionStatus::Outdated)? {
        // Another path outdated or withdrew it, or removed it with its
        // workspace, which retiring wants too.
        Transition::Moved | Transition::Stale(_) | Transition::Gone => Ok(()),
    }
}

pub(super) fn close(
    tx: &Write<'_>,
    mut request: ApprovalRequest,
    from: &[DecisionStatus],
    status: DecisionStatus,
) -> Result<Transition<DecisionStatus>> {
    let moved = row::transition(tx, &request.key, from, status)?;
    if moved == Transition::Moved {
        request.status = status;
        request.active = false;
        row::write(tx, &request)?;
    }
    Ok(moved)
}

fn own_request(read: &Read<'_>, space: &Space, number: ItemNumber) -> Result<ApprovalRequest> {
    by_number(read, number)?
        .filter(|request| request.space_id == space.id)
        .with_context(|| {
            format!(
                "space {} has no approval request {number}",
                space.name,
                number = number.approval()
            )
        })
}

/// Withdraw `selected`, retracting the user's unread notice of it, or
/// else telling whoever was told of it.
pub(super) fn record_withdrawal(
    tx: &Write<'_>,
    records: &dyn Records,
    selected: &ApprovalRequest,
) -> Result<(ApprovalRequest, FollowUps)> {
    let request = withdraw(tx, selected)?;
    let retracted = notifications::retract_about(tx, AlertKind::ApprovalRequested, &request.key);
    let mut follow_ups = match retracted {
        true => FollowUps::default(),
        false => notices::announce_withdrawal(tx, records, &request)?,
    };
    if request.target.is_proposal() {
        follow_ups.add(FollowUp::PruneProposalFiles(Box::new(request.clone())));
    }
    Ok((request, follow_ups))
}

/// The stored request is found by its key, so a later request that took the
/// number since it was selected is never withdrawn in its place.
pub fn withdraw(tx: &Write<'_>, selected: &ApprovalRequest) -> Result<ApprovalRequest> {
    let id = selected.number;
    let gone = || {
        format!(
            "approval request {id} was decided meanwhile",
            id = id.approval()
        )
    };
    let request = by_key(&tx.read(), &selected.key)?.with_context(gone)?;
    if let Some(url) = &request.url {
        bail!(
            "approval request {id} already opened {url}",
            id = id.approval()
        );
    }
    let withdrawn = DecisionStatus::Withdrawn;
    let moved = match request.target {
        Target::IssueOpen => proposals::conclude(tx, &request.key, withdrawn)?,
        _ => close(tx, request.clone(), &[DecisionStatus::Pending], withdrawn)?,
    };
    match moved {
        Transition::Moved => Ok(ApprovalRequest {
            status: withdrawn,
            active: false,
            ..request
        }),
        Transition::Stale(status) => {
            bail!(
                "approval request {id} is {status}; only pending requests can be withdrawn",
                id = id.approval()
            )
        }
        Transition::Gone => bail!(gone()),
    }
}

/// Cancel requests or end lease grants; retain approved workspace grants.
pub fn release(tx: &Write<'_>, owner: &SpaceId, target: &Target, name: &str) -> Result<bool> {
    let Some(mut request) = current(&tx.read(), owner, target, name)? else {
        return Ok(false);
    };
    if request.status == DecisionStatus::Approved && request.lifetime == Lifetime::Workspace {
        request.active = false;
        row::write(tx, &request)?;
    } else {
        row::remove(tx, &request.key)?;
    }
    Ok(true)
}

/// Returns the request still awaiting or refused a decision, or none when an
/// approval lets the merge proceed.
pub fn request_merge(
    tx: &Write<'_>,
    mut request: ApprovalRequest,
) -> Result<Option<ApprovalRequest>> {
    let held = current(&tx.read(), &request.space_id, &request.target, MERGE)?;
    match merge_run(held, &request) {
        MergeRun::Asks => {}
        MergeRun::Replaces(held) => retire(tx, &held.key)?,
        MergeRun::AsksAgain(held) => request.reason = held.reason,
        MergeRun::Proceeds(held) => {
            use_up(tx, held)?;
            return Ok(None);
        }
    }
    check(tx, request)
}

#[derive(Debug)]
pub(super) enum MergeRun {
    Asks,
    Replaces(ApprovalRequest),
    Proceeds(ApprovalRequest),
    AsksAgain(ApprovalRequest),
}

pub(super) fn merge_run(held: Option<ApprovalRequest>, request: &ApprovalRequest) -> MergeRun {
    match held {
        None => MergeRun::Asks,
        Some(held) if held.specification != request.specification => MergeRun::Replaces(held),
        Some(held) if held.status == DecisionStatus::Approved => MergeRun::Proceeds(held),
        Some(held) => MergeRun::AsksAgain(held),
    }
}

fn use_up(tx: &Write<'_>, request: ApprovalRequest) -> Result<()> {
    row::write(
        tx,
        &ApprovalRequest {
            active: false,
            ..request
        },
    )
}

/// Returns the request still awaiting or refused a decision. An approval
/// lets the action proceed once, so one that `takes` it releases the request.
pub fn request_action(
    tx: &Write<'_>,
    request: ApprovalRequest,
    takes: bool,
) -> Result<Option<ApprovalRequest>> {
    if let Some(existing) = current(
        &tx.read(),
        &request.space_id,
        &request.target,
        &request.name,
    )? && existing.status == DecisionStatus::Approved
        && existing.specification == request.specification
    {
        if takes {
            release(tx, &existing.space_id, &existing.target, &existing.name)?;
        }
        return Ok(None);
    }
    check(tx, request)
}

impl Coordination {
    pub async fn report_undecodable_requests(&self) -> Result<()> {
        for (key, error) in row::undecodable(&self.store.state()) {
            log!("approvals: request {key} is left out of lists: {error:#}");
        }
        Ok(())
    }

    /// Runs before the gate or anyone decides the pending requests.
    pub async fn forget_earlier_pushes(&self, recorded: BTreeSet<String>) -> Result<()> {
        (self.store)
            .write(move |tx| proposals::forget_pushes(tx, &recorded))
            .await
    }

    pub async fn request_approval(
        &self,
        request: ApprovalRequest,
    ) -> Result<Option<ApprovalRequest>> {
        self.store.write(move |tx| check(tx, request)).await
    }

    pub async fn request_merge_approval(
        &self,
        request: ApprovalRequest,
    ) -> Result<Option<ApprovalRequest>> {
        self.store.write(move |tx| request_merge(tx, request)).await
    }

    pub async fn has_pending_push(&self, workspace_id: &SpaceId) -> Result<bool> {
        let id = workspace_id.to_owned();
        self.store
            .read(move |read| proposals::push_pending(read, &id))
            .await
    }

    pub async fn withdraw_approval(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        number: ItemNumber,
    ) -> Result<ApprovalRequest> {
        let space = daemon.spaces().space(selector).await?;
        let space_id = space.id.to_owned();
        let selected = self
            .store
            .read(move |read| own_request(read, &space, number))
            .await?;
        // Deciding a proposal opens its item under the claim on the space's items before
        // forgetting the request, which withdrawal must not split.
        let _decision = match selected.target.is_proposal() {
            true => Some(self.claims.space_items([space_id]).await?),
            false => None,
        };
        if let Some(current) = self.approval_by_key(&selected.key).await? {
            daemon.links().ensure_not_pushing(&current)?;
        }
        let _announcement = self.claim_announcement(&selected.key).await?;
        let records = self.records.clone();
        let (request, follow_ups) = (self.store)
            .write(move |tx| record_withdrawal(tx, &*records, &selected))
            .await?;
        self.follow_up(daemon, follow_ups).await;
        Ok(request)
    }

    pub async fn retire_approval(&self, key: String) -> Result<()> {
        self.store.write(move |tx| retire(tx, &key)).await
    }

    pub async fn approval_requests(
        &self,
        daemon: &dyn Daemon,
        selector: Option<&SpaceSelector>,
    ) -> Result<Vec<ApprovalRequest>> {
        let space = match selector {
            Some(selector) => Some(daemon.spaces().space(selector).await?.id.clone()),
            None => None,
        };
        self.store
            .read(move |read| list_of_space(read, space.as_ref()))
            .await
    }

    pub async fn approval_by_key(&self, key: &str) -> Result<Option<ApprovalRequest>> {
        let key = key.to_owned();
        self.store.read(move |read| by_key(read, &key)).await
    }

    pub async fn show_approval(&self, number: ItemNumber) -> Result<ApprovalRequest> {
        self.store.read(move |read| known(read, number)).await
    }

    pub async fn approval_request(&self, number: ItemNumber) -> Result<Option<ApprovalRequest>> {
        self.store.read(move |read| by_number(read, number)).await
    }
}
