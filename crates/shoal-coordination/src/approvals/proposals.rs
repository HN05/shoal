//! Issues and PRs a scoped caller proposed instead of opening them. A
//! decided proposal is no longer stored.
use anyhow::{Context, Result, ensure};
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceName;
use shoal_store::among::Among;
use shoal_store::transitions::Transition;
use shoal_store::{Read, Write};
use std::collections::HashSet;
use std::path::Path;

use super::row::Selected;
use super::{
    ApprovalRequest, DecisionStatus, Specification, Target, row,
    store::{by_key, current, ensure_asks, list, retire},
};
use crate::forge::items::attach::Attachment;
use crate::{item_numbers, store};
use shoal_forge::items::attach;
pub use shoal_protocol::approvals::{Duplicate, PR, ProposalDecision};

/// A stored proposal, and whether this call recorded it.
pub type Recorded = (ApprovalRequest, bool);

/// Record a proposed issue for the repository it names, else the space's,
/// or return the identical one the space proposed before and the user has
/// not decided.
pub fn propose_issue(tx: &Write<'_>, mut request: ApprovalRequest) -> Result<Recorded> {
    shoal_store::require_ready_space(&tx.state(), &request.space_id)?;
    let repository = match request.repository_id.clone() {
        Some(repository) => repository,
        None => (space_record(&tx.read(), &request.space_id)?.1)
            .context("a space without a repository names the repository of its proposal")?,
    };
    let existing = repository_proposals(&tx.read(), &repository)?
        .into_iter()
        .find(|r| {
            r.space_id == request.space_id
                && r.status == DecisionStatus::Pending
                && same_issue(r, &request)
        });
    if let Some(existing) = existing {
        return Ok((existing, false));
    }
    request.repository_id = Some(repository);
    Ok((insert(tx, request)?, true))
}

fn same_issue(one: &ApprovalRequest, other: &ApprovalRequest) -> bool {
    let (Some(one), Some(other)) = (one.proposed_issue(), other.proposed_issue()) else {
        return false;
    };
    one.issue == other.issue
        && one.repository == other.repository
        && one.link == other.link
        && one.blockers == other.blockers
}

/// Record the workspace's PR proposal. A pending one from the same
/// workspace branch, for the same head, commit and head repository, is
/// returned with the user's edits; any other is outdated.
pub fn propose_pull(tx: &Write<'_>, request: ApprovalRequest) -> Result<Recorded> {
    store::require_ready(&tx.state(), &request.space_id)?;
    if let Some(existing) = current(&tx.read(), &request.space_id, &Target::PrOpen, PR)? {
        if existing.status == DecisionStatus::Pending && same_pull(&existing, &request) {
            return Ok((existing, false));
        }
        retire(tx, &existing.key)?;
    }
    // Approving the PR pushes the branch, so a separate request to push it
    // is no longer needed.
    if let Some(push) = request.pending_push()
        && let Some(separate) = current(
            &tx.read(),
            &request.space_id,
            &Target::Push,
            &push.request_name(),
        )?
    {
        retire(tx, &separate.key)?;
    }
    Ok((insert(tx, request)?, true))
}

/// Whether two PR proposals open the same PR from the same work: the same
/// head and head repository, workspace branch and commit, and whether
/// approval pushes first.
pub(super) fn same_pull(one: &ApprovalRequest, other: &ApprovalRequest) -> bool {
    let key = |request: &ApprovalRequest| {
        request.proposed_pull().map(|proposed| {
            let pull = &proposed.pull;
            (
                pull.head.clone(),
                pull.head_repository.clone(),
                proposed.branch.clone(),
                proposed.commit.clone(),
                proposed.push.is_some(),
            )
        })
    };
    key(one) == key(other)
}

/// Record the workspace's push of one ref. A pending request for the same
/// push is returned, as is a pending PR proposal that pushes it; any other
/// request for the ref is outdated.
pub fn propose_push(tx: &Write<'_>, request: ApprovalRequest) -> Result<Recorded> {
    store::require_ready(&tx.state(), &request.space_id)?;
    let push = request
        .pending_push()
        .context("the push request has no push")?;
    let same = |r: &ApprovalRequest| {
        r.status == DecisionStatus::Pending
            && r.pending_push()
                .is_some_and(|other| other.is_same_push(push))
    };
    if let Some(pull) = current(&tx.read(), &request.space_id, &Target::PrOpen, PR)?.filter(same) {
        return Ok((pull, false));
    }
    if let Some(existing) = current(&tx.read(), &request.space_id, &Target::Push, &request.name)? {
        if same(&existing) {
            return Ok((existing, false));
        }
        retire(tx, &existing.key)?;
    }
    Ok((insert(tx, request)?, true))
}

/// Record the space's proposed change to a label. A pending one for the
/// same label with the same change is returned; any other for that label is
/// outdated.
pub fn propose_label(tx: &Write<'_>, request: ApprovalRequest) -> Result<Recorded> {
    shoal_store::require_ready_space(&tx.state(), &request.space_id)?;
    let target = Target::LabelChange;
    if let Some(existing) = current(&tx.read(), &request.space_id, &target, &request.name)? {
        if existing.status == DecisionStatus::Pending
            && existing.specification == request.specification
        {
            return Ok((existing, false));
        }
        retire(tx, &existing.key)?;
    }
    Ok((insert(tx, request)?, true))
}

fn insert(tx: &Write<'_>, mut request: ApprovalRequest) -> Result<ApprovalRequest> {
    ensure_asks(&tx.read(), &request.space_id)?;
    request.space = Some(space_record(&tx.read(), &request.space_id)?.0);
    request.key = uuid::Uuid::new_v4().to_string();
    request.number = item_numbers::next(&tx.read(), &request.space_id)?;
    row::insert(tx, &request)?;
    crate::events::record_approval(tx, crate::events::EventKind::ApprovalRequested, &request)?;
    Ok(request)
}

/// The name and repository of the space `id`, a workspace or a chat, which
/// may have none.
fn space_record(db: &Read<'_>, id: &SpaceId) -> Result<(SpaceName, Option<RepositoryId>)> {
    let named =
        shoal_store::spaces::named(db.state(), id).with_context(|| format!("no space {id}"))?;
    Ok((named.name, named.repository))
}

/// The issue proposals of a repository, oldest first.
fn repository_proposals(
    read: &Read<'_>,
    repository: &RepositoryId,
) -> Result<Vec<ApprovalRequest>> {
    Selected::of_repository(read.state(), repository)
        .filter(|request| *request.target() == Target::IssueOpen)
        .requests(read)
}

/// Store the pending proposal's changed record, such as the user's edits or
/// a duplicate's finding.
pub fn save(tx: &Write<'_>, request: &ApprovalRequest) -> Result<()> {
    let stored = by_key(&tx.read(), &request.key)?;
    ensure!(
        stored.is_some_and(|stored| stored.status == DecisionStatus::Pending),
        "approval request {} is no longer pending",
        request.number.approval()
    );
    row::write(tx, request)
}

/// Forget the pushes that pending requests name, which an earlier daemon
/// ran: this daemon runs none of them. Each request then waits for whoever
/// decides it again, and a lost push's end no longer decides it.
pub fn forget_pushes(tx: &Write<'_>) -> Result<()> {
    let read = tx.read();
    let pending = Selected::every(read.state())
        .filter(|request| request.status() == DecisionStatus::Pending)
        .requests(&read)?;
    for request in pending
        .into_iter()
        .filter(|request| request.operation.is_some())
    {
        let forgotten = ApprovalRequest {
            operation: None,
            ..request
        };
        row::write(tx, &forgotten)?;
    }
    Ok(())
}

/// Forget a decided proposal; the agent's message carries the outcome.
pub fn remove(tx: &Write<'_>, key: &str) -> Result<()> {
    row::remove(tx, key)
}

/// Forget the proposal stored under `key` as it moves from pending to
/// `status`, as a decided one goes; what the move found.
pub fn conclude(
    tx: &Write<'_>,
    key: &str,
    status: DecisionStatus,
) -> Result<Transition<DecisionStatus>> {
    let pending = [DecisionStatus::Pending];
    let moved = row::transition(tx, key, &pending, status)?;
    if moved == Transition::Moved {
        remove(tx, key)?;
    }
    Ok(moved)
}

/// Whether a push request of the workspace waits for the user, which keeps
/// the workspace from unattended removal.
pub fn push_pending(read: &Read<'_>, workspace: &SpaceId) -> Result<bool> {
    Ok(push_pending_among(read, &Among::new([workspace]))?.contains(workspace))
}

/// The workspaces `among` covers for which [`push_pending`] holds.
pub fn push_pending_among(read: &Read<'_>, among: &Among) -> Result<HashSet<SpaceId>> {
    let state = read.state();
    let made = (among.ids().iter()).fold(Selected::none(), |made, id| {
        made.and(Selected::of_space(state, id))
            .and(Selected::proposed_by(state, id))
    });
    let pending = made.filter(|request| {
        *request.target() == Target::Push
            && request.active()
            && request.status() == DecisionStatus::Pending
    });
    owners(read, pending)
}

/// The workspaces `among` covers whose PR proposal waits for the user,
/// which keeps the workspace from unattended removal.
pub fn pull_pending_among(read: &Read<'_>, among: &Among) -> Result<HashSet<SpaceId>> {
    let state = read.state();
    let made = (among.ids().iter()).fold(Selected::none(), |made, id| {
        made.and(Selected::of_space(state, id))
    });
    let pending = made.filter(|request| {
        *request.target() == Target::PrOpen
            && request.name() == PR
            && request.active()
            && request.status() == DecisionStatus::Pending
    });
    owners(read, pending)
}

/// The spaces of the requests `selected`, leaving out those whose record
/// does not decode, as lists of requests do.
fn owners(read: &Read<'_>, selected: Selected<'_>) -> Result<HashSet<SpaceId>> {
    let requests = selected.requests(read)?;
    Ok(requests
        .into_iter()
        .map(|request| request.space_id)
        .collect())
}

/// Point the pending proposals' copies below `source`, a repository
/// directory moved to `destination`, at their new place, in their files and
/// the descriptions that show them, in the caller's transaction.
pub fn rebase_files(tx: &Write<'_>, source: &Path, destination: &Path) -> Result<()> {
    let pending = list(&tx.read(), None)?
        .into_iter()
        .filter(|request| request.status == DecisionStatus::Pending);
    for mut request in pending {
        let mut moved = false;
        for (body, attachments) in shown_files(&mut request.specification) {
            moved |= rebase(body, attachments, source, destination);
        }
        if moved {
            row::write(tx, &request)?;
        }
    }
    Ok(())
}

/// Each description a proposal posts with the files it shows: an issue's
/// and its duplicates' findings, or a PR's.
fn shown_files(specification: &mut Specification) -> Vec<(&mut String, &mut Vec<Attachment>)> {
    match specification {
        Specification::Issue(issue) => {
            let findings = (issue.duplicates.iter_mut())
                .map(|finding| (&mut finding.body, &mut finding.attachments));
            std::iter::once((&mut issue.issue.body, &mut issue.issue.attachments))
                .chain(findings)
                .collect()
        }
        Specification::Pull(pull) => vec![(&mut pull.pull.body, &mut pull.pull.attachments)],
        _ => Vec::new(),
    }
}

/// Point `attachments` below `source` and the references `body` makes to
/// them below `destination` instead; whether any was.
fn rebase(
    body: &mut String,
    attachments: &mut [Attachment],
    source: &Path,
    destination: &Path,
) -> bool {
    let moved: Vec<_> = attachments
        .iter()
        .map(|attachment| Attachment {
            path: match attachment.path.strip_prefix(source) {
                Ok(inside) => destination.join(inside),
                Err(_) => attachment.path.clone(),
            },
            alt: attachment.alt.clone(),
        })
        .collect();
    if moved == attachments {
        return false;
    }
    *body = attach::retarget(body, attachments, &moved);
    attachments.clone_from_slice(&moved);
    true
}

#[cfg(test)]
mod tests;
