use anyhow::Result;
use shoal_daemon_base::approval_requests::ApprovalRequestExt;
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::approvals::{ApprovalRequest, HoldSpecification, Specification};
use shoal_protocol::config::repo::Lifetime;
use shoal_protocol::item_numbers::ItemNumber;
use shoal_store::{Read, Write};

use crate::approvals::row;

/// The pending request `key` of the space `space` for `target` and
/// `name`, numbered `number`, whose specification holds nothing a test
/// reads.
fn request(
    key: &str,
    space: &SpaceId,
    (target, name): (&str, &str),
    number: ItemNumber,
) -> Result<ApprovalRequest> {
    let specification = Specification::Hold(HoldSpecification { hold: name.into() });
    let mut request = ApprovalRequest::new(
        space,
        target.parse()?,
        name,
        specification,
        Lifetime::Workspace,
        Some("a test asks"),
    );
    request.key = key.into();
    request.number = number;
    Ok(request)
}

/// Record the pending approval request `key` of the space `space` for
/// `target` and `name`, numbered `number`.
pub fn access_request(
    tx: &Write<'_>,
    key: &str,
    space: &SpaceId,
    target: (&str, &str),
    number: ItemNumber,
) -> Result<()> {
    row::insert(tx, &request(key, space, target, number)?)
}

/// Record the pending issue proposal `key` of the space `proposer`, which
/// the repository `repository` owns, numbered `number`.
pub fn issue_proposal(
    tx: &Write<'_>,
    key: &str,
    repository: &RepositoryId,
    proposer: &SpaceId,
    number: ItemNumber,
) -> Result<()> {
    let mut proposal = request(key, proposer, ("issue_open", "issue"), number)?;
    proposal.repository_id = Some(repository.clone());
    row::insert(tx, &proposal)
}

/// Have the stored request `key` hold a gate's step whose details its
/// state does not take, so its record gives no request back.
pub fn corrupt_request(tx: &Write<'_>, key: &str) -> Result<()> {
    row::corrupt_gate(tx, key)
}

/// Forget the request numbered `number`, as a test of a number no item
/// names needs.
pub fn remove_request(tx: &Write<'_>, number: ItemNumber) -> Result<()> {
    if let Some(request) = row::by_number(&tx.read(), number)? {
        row::remove(tx, &request.key)?;
    }
    Ok(())
}

/// Delete the thread `id` with what goes with it, as a test of a thread
/// that went needs.
pub fn delete_thread(tx: &Write<'_>, id: i64) -> Result<()> {
    crate::threads::delete_threads(tx, &[id])
}

/// Delete the thread numbered `number`, as a test of a number no item
/// names needs.
pub fn remove_thread(tx: &Write<'_>, number: ItemNumber) -> Result<()> {
    let state = tx.state();
    let numbered = shoal_store::thread_numbers::numbered(&state, number.space, number.item);
    match numbered.map(|thread| thread.id) {
        Some(id) => delete_thread(tx, id),
        None => Ok(()),
    }
}

/// Store `request` under its key, keeping the number a stored request with
/// that key holds or taking a free one.
pub fn save_request(tx: &Write<'_>, request: &ApprovalRequest) -> Result<()> {
    let number = match row::number_of(&tx.state(), &request.key) {
        Some(number) => number,
        None => crate::item_numbers::next(&tx.read(), &request.space_id)?,
    };
    row::remove(tx, &request.key)?;
    row::insert(
        tx,
        &ApprovalRequest {
            number,
            ..request.clone()
        },
    )
}

/// Forget the request stored under `key`.
pub fn remove_request_by_key(tx: &Write<'_>, key: &str) -> Result<()> {
    row::remove(tx, key)
}

/// Forget the requests the space `space` made for `target`.
pub fn remove_requests_for(tx: &Write<'_>, space: &SpaceId, target: &str) -> Result<()> {
    let target: shoal_protocol::approvals::Target = target.parse()?;
    let made = crate::approvals::store::list(&tx.read(), Some(space))?;
    for request in made.into_iter().filter(|request| request.target == target) {
        row::remove(tx, &request.key)?;
    }
    Ok(())
}

/// The number the request stored under `key` holds.
pub fn request_number(state: &shoal_store::State, key: &str) -> Option<ItemNumber> {
    row::number_of(state, key)
}

/// Make the request numbered `number` the space `space`'s, as when its
/// number names another record.
pub fn give_request(tx: &Write<'_>, number: ItemNumber, space: &SpaceId) -> Result<()> {
    row::give_to(tx, number, space)
}

/// Make the thread numbered `number` the space `space`'s, numbered and
/// opened there, as when its number names another record.
pub fn give_thread(tx: &Write<'_>, number: ItemNumber, space: &SpaceId) -> Result<()> {
    crate::threads::give_to(tx, number, space)
}

/// Record an open question numbered `number` that the space `space`
/// opened and holds; its record ID.
pub fn thread(tx: &Write<'_>, space: &SpaceId, number: ItemNumber) -> Result<i64> {
    crate::threads::seed(tx, space, space, number)
}

/// Record an open question numbered `number` that the space `opener`
/// opened and asked in, which waits for the space `holder`; its record ID.
pub fn waiting_thread(
    tx: &Write<'_>,
    opener: &SpaceId,
    holder: &SpaceId,
    number: ItemNumber,
) -> Result<i64> {
    let thread = crate::threads::seed(tx, opener, holder, number)?;
    crate::threads::seed_post(tx, thread, opener)?;
    Ok(thread)
}

/// The number each thread numbered in the space `space` has, none for an
/// unnumbered one, by the thread's record ID.
pub fn thread_numbers(read: &Read<'_>, space: &SpaceId) -> Result<Vec<Option<u32>>> {
    crate::threads::numbers_of_space(read, space)
}

/// Record an open question in the space `space`, numbered 1 there, with
/// one post of its; the post's record ID.
pub fn post(tx: &Write<'_>, space: &SpaceId) -> Result<i64> {
    let number = ItemNumber {
        space: 1.into(),
        item: 1,
    };
    let thread = thread(tx, space, number)?;
    crate::threads::seed_post(tx, thread, space)
}

/// Every approval request's target, as text, with the space that made it,
/// what a test of what a change kept reads.
pub fn request_owners(tx: &Write<'_>) -> Result<Vec<(String, SpaceId)>> {
    let requests = crate::approvals::store::list(&tx.read(), None)?;
    Ok((requests.into_iter())
        .map(|request| (request.key, request.space_id))
        .collect())
}
