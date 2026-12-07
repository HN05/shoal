//! The store of approval requests.
use crate::{Coordination, daemon::Daemon};
use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, OptionalExtension, Params, params};
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_protocol::config::repo::Lifetime;
use shoal_store::Write;
use shoal_store::transitions::Transition;

use super::row::RequestLifecycle;
use super::{
    ApprovalRequest, DecisionStatus, MERGE, ReasonRequired, Released, Target, proposals, row,
};
use crate::{
    events::{self, EventKind},
    follow_ups::{FollowUp, FollowUps},
    item_numbers::{self, ItemKind, ItemNumber},
    log,
    model::Space,
    notifications::{self, AlertKind},
};
use shoal_protocol::space_names::SpaceSelector;

pub(super) const COLUMNS: &str = row::select!();
pub const BY_KEY: &str = row::select!("WHERE id=?1");
const BY_NUMBER: &str = row::select!("WHERE space_number=?1 AND number=?2");
pub const CURRENT: &str =
    row::select!("WHERE space_id=?1 AND target_key=?2 AND name=?3 AND active=1");
pub const CANDIDATES: &str = row::select!("WHERE space_id=?1 AND target_key=?2 ORDER BY rowid");

/// Whether a request the repository owns, an issue proposal, was made by
/// the space `?1`.
const REPOSITORY_OWNED: &str = "proposer_id=?1";

/// Whether the space `?1` decides a request routed to it.
const DECIDED_BY: &str = "decider=?1";

fn lookup(db: &Connection, sql: &str, params: impl Params) -> Result<Option<ApprovalRequest>> {
    db.query_row(sql, params, row::read)
        .optional()?
        .map(row::decode)
        .transpose()
}

/// Why each stored request whose record does not decode fails, by its key.
pub(super) fn undecodable(db: &Connection) -> Result<Vec<(String, anyhow::Error)>> {
    row::undecodable(db.prepare(COLUMNS)?.query_map([], row::read)?)
}

pub fn by_key(db: &Connection, key: &str) -> Result<Option<ApprovalRequest>> {
    lookup(db, BY_KEY, [key])
}

/// The requests routed to the space `id`, in the order they were made.
pub(super) fn list_decided(db: &Connection, id: &SpaceId) -> Result<Vec<ApprovalRequest>> {
    row::decode_each(
        db.prepare(&format!("{COLUMNS} WHERE {DECIDED_BY} ORDER BY rowid"))?
            .query_map([id], row::read)?,
    )
}

/// How many requests of the space `id` wait for a decision: those it
/// made or proposed, and those routed to it to decide.
pub fn pending_count(db: &Connection, id: &SpaceId) -> Result<usize> {
    let pending = |request: &&ApprovalRequest| request.status == DecisionStatus::Pending;
    Ok(list_of_space(db, Some(id))?.iter().filter(pending).count())
}

/// Whether a request the space `id` made or proposed waits for a decision,
/// which reaches it once made.
pub fn waits_for_decision(db: &Connection, id: &SpaceId) -> Result<bool> {
    let waiting =
        |request: &ApprovalRequest| request.active && request.status == DecisionStatus::Pending;
    Ok(list(db, Some(id))?.iter().any(waiting))
}

/// Give the pending requests the space `id` decides to space 0, which
/// holds them until they pass on, as it ends, is saved or is removed, in
/// the caller's transaction, before the removal takes the space above it
/// from the tree; the requests as they were, which name it as their
/// decider.
pub fn release_decided_by(tx: &Write<'_>, id: &SpaceId) -> Result<Released> {
    let mut requests = list_decided(tx, id)?;
    requests.retain(|request| request.status == DecisionStatus::Pending);
    for request in &requests {
        let held = ApprovalRequest {
            decider: None,
            ..request.clone()
        };
        row::write(tx, &held)?;
    }
    let above = tx
        .query_row(
            "SELECT parent_id FROM space_parents WHERE space_id=?1",
            [id],
            |row| row.get(0),
        )
        .optional()?
        .unwrap_or_else(SpaceId::root);
    Ok(Released { above, requests })
}

/// Delete the requests of the space `id` that bind its worktree, its branch
/// or its leases, which go with them as it becomes a chat; its requests to
/// take actions stay.
pub fn drop_worktree_requests(tx: &Write<'_>, id: &SpaceId) -> Result<()> {
    tx.execute(
        "DELETE FROM access_requests WHERE space_id=?1 AND target_key NOT LIKE 'action/%'",
        [id],
    )?;
    Ok(())
}

/// Give the request stored under `key` back to the user while it is pending
/// and still `decider`'s, in the caller's transaction.
pub(super) fn give_back(tx: &Write<'_>, key: &str, decider: Option<&SpaceId>) -> Result<()> {
    let Some(mut stored) = by_key(tx, key)? else {
        return Ok(());
    };
    if stored.status == DecisionStatus::Pending && stored.decider.as_ref() == decider {
        stored.decider = None;
        row::write(tx, &stored)?;
    }
    Ok(())
}

pub fn by_number(db: &Connection, number: ItemNumber) -> Result<Option<ApprovalRequest>> {
    lookup(db, BY_NUMBER, params![number.space, number.item])
}

/// Number the requests of the space `id` after its new number `to`,
/// instead of `from`: its own, and the issues it proposed for its
/// repository.
pub fn renumber(tx: &Write<'_>, id: &SpaceId, from: SpaceNumber, to: SpaceNumber) -> Result<()> {
    tx.execute(
        &format!(
            "UPDATE access_requests SET space_number=?3
            WHERE space_number=?2 AND (space_id=?1 OR {REPOSITORY_OWNED})"
        ),
        params![id, from, to],
    )?;
    Ok(())
}

/// Give the issue proposals of a removed space that hold the number
/// `from` the number `to`; whether any did. A live space's proposals keep
/// its number, which may be `from` once the removed space's were decided.
pub fn renumber_reserved(tx: &Write<'_>, from: SpaceNumber, to: SpaceNumber) -> Result<bool> {
    let renumbered = tx.execute(
        "UPDATE access_requests SET space_number=?2
            WHERE space_id IS NULL AND space_number=?1
                AND proposer_id NOT IN (SELECT id FROM spaces)",
        params![from, to],
    )?;
    Ok(renumbered > 0)
}

/// Every request, or those `owner` made, including the issues it proposed
/// for its repository.
pub fn list(db: &Connection, owner: Option<&SpaceId>) -> Result<Vec<ApprovalRequest>> {
    row::decode_each(
        db.prepare(&format!(
            "{COLUMNS} WHERE ?1 IS NULL OR space_id=?1 OR {REPOSITORY_OWNED}
        ORDER BY rowid"
        ))?
        .query_map([owner], row::read)?,
    )
}

/// The oldest request the space `id` made or proposed that waits for the
/// user's decision: no push the user approved runs for it, as `pushing`
/// tells of an operation.
pub fn oldest_for_user(
    db: &Connection,
    id: &SpaceId,
    pushing: &dyn Fn(&str) -> bool,
) -> Result<Option<ApprovalRequest>> {
    let pending = row::decode_each(
        db.prepare(&format!(
            "{COLUMNS} WHERE (space_id=?1 OR {REPOSITORY_OWNED})
                AND status=?2
            ORDER BY rowid"
        ))?
        .query_map(params![id, DecisionStatus::Pending], row::read)?,
    )?;
    Ok(pending.into_iter().find(|request| {
        request.waits_for_user() && !request.operation.as_deref().is_some_and(pushing)
    }))
}

/// Every request, or those the space `space` made, proposed or decides, in
/// the order they were made: what the space lists.
pub fn list_of_space(db: &Connection, space: Option<&SpaceId>) -> Result<Vec<ApprovalRequest>> {
    row::decode_each(
        db.prepare(&format!(
            "{COLUMNS} WHERE ?1 IS NULL OR space_id=?1 OR {REPOSITORY_OWNED} OR {DECIDED_BY}
        ORDER BY rowid"
        ))?
        .query_map([space], row::read)?,
    )
}

pub fn current(
    db: &Connection,
    owner: &SpaceId,
    target: &Target,
    name: &str,
) -> Result<Option<ApprovalRequest>> {
    lookup(db, CURRENT, params![owner, target, name])
}

/// The caller holds the allocation transaction (or simulator gate). The exact
/// specification includes effective policy, so a changed policy cannot reuse a grant.
pub fn check(tx: &Write<'_>, mut request: ApprovalRequest) -> Result<Option<ApprovalRequest>> {
    shoal_store::require_ready_space(tx, &request.space_id)?;
    if let Some(existing) = current(tx, &request.space_id, &request.target, &request.name)? {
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
    if reusable_grant(tx, &request)? {
        return Ok(None);
    }
    ensure!(!request.reason.trim().is_empty(), ReasonRequired);
    crate::validate::reason("approval", Some(&request.reason))?;
    ensure_asks(tx, &request.space_id)?;
    let space = shoal_store::space_records::name_of(tx, &request.space_id)?;
    request.space = Some(space.context("the space that asks is gone")?);
    request.key = uuid::Uuid::new_v4().to_string();
    request.number = item_numbers::next(tx, &request.space_id)?;
    row::insert(tx, &request)?;
    events::record_approval(tx, EventKind::ApprovalRequested, &request)?;
    Ok(Some(request))
}

/// Refuse a request of the space `id` below the system space: the
/// machine's own work runs with no permissions and asks no one for any.
pub(super) fn ensure_asks(db: &Connection, id: &SpaceId) -> Result<()> {
    let above = shoal_store::tree::ancestors(db, id)?;
    ensure!(
        !above.iter().any(|space| space.id.is_system()),
        "the machine's own work asks no one for approval: space {id} is below the system space"
    );
    Ok(())
}

fn reusable_grant(db: &Connection, request: &ApprovalRequest) -> Result<bool> {
    // Released workspace grants remain candidates.
    let candidates = row::decode_each(
        db.prepare(CANDIDATES)?
            .query_map(params![request.space_id, request.target], row::read)?,
    )?;
    Ok(candidates.iter().any(|r| {
        r.status == DecisionStatus::Approved
            && r.lifetime == Lifetime::Workspace
            && r.target == request.target
            && r.specification == request.specification
            && r.lifetime == request.lifetime
    }))
}

/// Keep the request stored under `key`, bound to a commit that no longer
/// applies because it was replaced, cancelled or found stale, as outdated
/// until its workspace is removed: its number is never reused for a newer
/// request, and deciding it is refused.
pub fn retire(tx: &Write<'_>, key: &str) -> Result<()> {
    let Some(request) = by_key(tx, key)? else {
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

/// Move `request`, as read in this transaction, from one of `from` to
/// `status`, keeping it undecidable until its workspace is removed; what the
/// move found.
pub(super) fn close(
    tx: &Write<'_>,
    mut request: ApprovalRequest,
    from: &[DecisionStatus],
    status: DecisionStatus,
) -> Result<Transition<DecisionStatus>> {
    let moved = RequestLifecycle::transition(tx, &request.key, from, status)?;
    if moved == Transition::Moved {
        request.status = status;
        request.active = false;
        row::write(tx, &request)?;
    }
    Ok(moved)
}

/// The space's request `number`, as the agent names it to withdraw.
fn own_request(db: &Connection, space: &Space, number: ItemNumber) -> Result<ApprovalRequest> {
    by_number(db, number)?
        .filter(|request| request.space_id == space.id)
        .with_context(|| format!("space {} has no approval request {number}", space.name))
}

/// [`withdraw`] the request `selected`, taking back its unread notification;
/// the request, with what follows: a proposal's files go, and a decider
/// who saw the request hears it needs no decision.
pub(super) fn record_withdrawal(
    tx: &Write<'_>,
    selected: &ApprovalRequest,
) -> Result<(ApprovalRequest, FollowUps)> {
    let request = withdraw(tx, selected)?;
    let retracted = notifications::retract_about(tx, AlertKind::ApprovalRequested, &request.key)?;
    let mut follow_ups = FollowUps::default();
    if request.target.is_proposal() {
        follow_ups.add(FollowUp::PruneProposalFiles(Box::new(request.clone())));
    }
    if !retracted {
        follow_ups.add(FollowUp::AnnounceWithdrawal(Box::new(request.clone())));
    }
    Ok((request, follow_ups))
}

/// Close the pending request `selected`, which its agent no longer needs. A
/// proposed issue goes as a decided one does, since it would outlive the
/// workspace; any other request stays as withdrawn, like an outdated one.
/// The stored request is found by its key, so a later request that took the
/// number since it was selected is never withdrawn in its place.
pub fn withdraw(tx: &Write<'_>, selected: &ApprovalRequest) -> Result<ApprovalRequest> {
    let id = selected.number;
    let gone = || format!("approval request {id} was decided meanwhile");
    let request = by_key(tx, &selected.key)?.with_context(gone)?;
    if let Some(url) = &request.url {
        bail!("approval request {id} already opened {url}");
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
            bail!("approval request {id} is {status}; only pending requests can be withdrawn")
        }
        Transition::Gone => bail!(gone()),
    }
}

/// Cancel requests or end lease grants; retain approved workspace grants.
pub fn release(tx: &Write<'_>, owner: &SpaceId, target: &Target, name: &str) -> Result<bool> {
    let Some(mut request) = current(tx, owner, target, name)? else {
        return Ok(false);
    };
    if request.status == DecisionStatus::Approved && request.lifetime == Lifetime::Workspace {
        request.active = false;
        row::write(tx, &request)?;
    } else {
        tx.execute("DELETE FROM access_requests WHERE id=?1", [&request.key])?;
    }
    Ok(true)
}

/// Record `request` for a merge or unmerge, as [`merge_run`] decides.
/// Returns the request still awaiting or refused a decision, or none when
/// an approval lets the merge proceed.
pub fn request_merge(
    tx: &Write<'_>,
    mut request: ApprovalRequest,
) -> Result<Option<ApprovalRequest>> {
    let held = current(tx, &request.space_id, &request.target, MERGE)?;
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

/// What a run of a merge does with the request its target holds.
#[derive(Debug)]
pub(super) enum MergeRun {
    /// No request holds it, so the run asks.
    Asks,
    /// The held request names another commit, push or warning, so this
    /// request replaces it.
    Replaces(ApprovalRequest),
    /// The held request approved this merge, which proceeds and uses it up.
    Proceeds(ApprovalRequest),
    /// The held request awaits or refused a decision on this merge, which
    /// asks again with the reason it was decided on.
    AsksAgain(ApprovalRequest),
}

/// Decide what the merge run that asks with `request` does with `held`, the
/// current request of its target.
pub(super) fn merge_run(held: Option<ApprovalRequest>, request: &ApprovalRequest) -> MergeRun {
    match held {
        None => MergeRun::Asks,
        Some(held) if held.specification != request.specification => MergeRun::Replaces(held),
        Some(held) if held.status == DecisionStatus::Approved => MergeRun::Proceeds(held),
        Some(held) => MergeRun::AsksAgain(held),
    }
}

/// Keep the approved `request`, which the command it lets has used, as no
/// longer current: the next run of the command asks again, and its number
/// is never reused.
fn use_up(tx: &Write<'_>, request: ApprovalRequest) -> Result<()> {
    row::write(
        tx,
        &ApprovalRequest {
            active: false,
            ..request
        },
    )
}

/// Record `request` for an action a permission held back, or find the one
/// recorded for the same action. Returns the request still awaiting or
/// refused a decision; an approval lets the action proceed once, so one
/// that `takes` it releases the request.
pub fn request_action(
    tx: &Write<'_>,
    request: ApprovalRequest,
    takes: bool,
) -> Result<Option<ApprovalRequest>> {
    if let Some(existing) = current(tx, &request.space_id, &request.target, &request.name)?
        && existing.status == DecisionStatus::Approved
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
    /// Log each stored request that lists leave out because its record does
    /// not decode. A record decodes again only once someone repairs it.
    pub async fn report_undecodable_requests(&self) -> Result<()> {
        for (key, error) in self.store.read(|db| undecodable(db)).await? {
            log!("approvals: request {key} is left out of lists: {error:#}");
        }
        Ok(())
    }

    /// Forget the pushes an earlier daemon ran for pending requests, before
    /// the gate or anyone decides them: see [`proposals::forget_pushes`].
    pub async fn forget_earlier_pushes(&self) -> Result<()> {
        self.store.write(proposals::forget_pushes).await
    }

    /// [`check`] in its own transaction, for allocations that claim nothing else.
    pub async fn request_approval(
        &self,
        request: ApprovalRequest,
    ) -> Result<Option<ApprovalRequest>> {
        self.store.write(move |tx| check(tx, request)).await
    }

    /// [`request_merge`] in its own transaction.
    pub async fn request_merge_approval(
        &self,
        request: ApprovalRequest,
    ) -> Result<Option<ApprovalRequest>> {
        self.store.write(move |tx| request_merge(tx, request)).await
    }

    /// Whether a push request of the workspace waits for the user's decision.
    pub async fn has_pending_push(&self, workspace_id: &SpaceId) -> Result<bool> {
        let id = workspace_id.to_owned();
        self.store
            .read(move |db| proposals::push_pending(db, &id))
            .await
    }

    /// Withdraw the pending request `number` of the space `selector`
    /// names, which its agent no longer needs, and take back its
    /// notification while unread; once shown, its decider is told instead.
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
            .read(move |db| own_request(db, &space, number))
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
        let (request, follow_ups) = (self.store)
            .write(move |tx| record_withdrawal(tx, &selected))
            .await?;
        self.follow_up(daemon, follow_ups).await;
        Ok(request)
    }

    /// [`retire`] in its own transaction, such as for a stale request.
    pub async fn retire_approval(&self, key: String) -> Result<()> {
        self.store.write(move |tx| retire(tx, &key)).await
    }

    /// Every request, or those the space `selector` names made, proposed or
    /// decides.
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
            .read(move |db| list_of_space(db, space.as_ref()))
            .await
    }

    /// The request stored under `key`, whatever number it has.
    pub async fn approval_by_key(&self, key: &str) -> Result<Option<ApprovalRequest>> {
        let key = key.to_owned();
        self.store.read(move |db| by_key(db, &key)).await
    }

    /// The request `number`, refusing a number that names none, or that
    /// names a question.
    pub async fn show_approval(&self, number: ItemNumber) -> Result<ApprovalRequest> {
        self.store
            .read(move |db| match by_number(db, number)? {
                Some(request) => Ok(request),
                None => Err(item_numbers::unknown(db, ItemKind::Approval, number)?),
            })
            .await
    }

    /// The approval request numbered `number`, if any, which tests read.
    pub async fn approval_request(&self, number: ItemNumber) -> Result<Option<ApprovalRequest>> {
        self.store.read(move |db| by_number(db, number)).await
    }
}
