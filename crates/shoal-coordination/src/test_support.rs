use anyhow::Result;
use shoal_daemon_base::approval_requests::ApprovalRequestExt;
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::approvals::{ApprovalRequest, HoldSpecification, Specification};
use shoal_protocol::config::repo::Lifetime;
use shoal_protocol::item_numbers::ItemNumber;
use shoal_store::{Read, Write};

use crate::approvals::row;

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

pub fn access_request(
    tx: &Write<'_>,
    key: &str,
    space: &SpaceId,
    target: (&str, &str),
    number: ItemNumber,
) -> Result<()> {
    row::insert(tx, &request(key, space, target, number)?)
}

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

pub fn corrupt_request(tx: &Write<'_>, key: &str) -> Result<()> {
    row::corrupt_gate(tx, key)
}

pub fn remove_request(tx: &Write<'_>, number: ItemNumber) -> Result<()> {
    if let Some(request) = row::by_number(&tx.read(), number)? {
        row::remove(tx, &request.key)?;
    }
    Ok(())
}

pub fn delete_thread(tx: &Write<'_>, id: i64) -> Result<()> {
    crate::threads::delete_threads(tx, &[id])
}

pub fn remove_thread(tx: &Write<'_>, number: ItemNumber) -> Result<()> {
    let state = tx.state();
    let numbered = shoal_store::thread_numbers::numbered(&state, number.space, number.item);
    match numbered.map(|thread| thread.id) {
        Some(id) => delete_thread(tx, id),
        None => Ok(()),
    }
}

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

pub fn remove_request_by_key(tx: &Write<'_>, key: &str) -> Result<()> {
    row::remove(tx, key)
}

pub fn remove_requests_for(tx: &Write<'_>, space: &SpaceId, target: &str) -> Result<()> {
    let target: shoal_protocol::approvals::Target = target.parse()?;
    let made = crate::approvals::store::list(&tx.read(), Some(space))?;
    for request in made.into_iter().filter(|request| request.target == target) {
        row::remove(tx, &request.key)?;
    }
    Ok(())
}

pub fn request_number(state: &shoal_store::State, key: &str) -> Option<ItemNumber> {
    row::number_of(state, key)
}

pub fn give_request(tx: &Write<'_>, number: ItemNumber, space: &SpaceId) -> Result<()> {
    row::give_to(tx, number, space)
}

pub fn give_thread(tx: &Write<'_>, number: ItemNumber, space: &SpaceId) -> Result<()> {
    crate::threads::give_to(tx, number, space)
}

pub fn thread(tx: &Write<'_>, space: &SpaceId, number: ItemNumber) -> Result<i64> {
    crate::threads::seed(tx, space, space, number)
}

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

pub fn thread_numbers(read: &Read<'_>, space: &SpaceId) -> Result<Vec<Option<u32>>> {
    crate::threads::numbers_of_space(read, space)
}

pub fn post(tx: &Write<'_>, space: &SpaceId) -> Result<i64> {
    let number = ItemNumber {
        space: 1.into(),
        item: 1,
    };
    let thread = thread(tx, space, number)?;
    crate::threads::seed_post(tx, thread, space)
}

pub fn request_owners(tx: &Write<'_>) -> Result<Vec<(String, SpaceId)>> {
    let requests = crate::approvals::store::list(&tx.read(), None)?;
    Ok((requests.into_iter())
        .map(|request| (request.key, request.space_id))
        .collect())
}
