//! The numbers of threads and approval requests in their space, which
//! share one sequence, as `docs/design/coordination.md` states. A number of
//! the other kind's item is refused, naming the command that takes it.
use anyhow::Result;
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_store::Read;

use crate::approvals::row;
use crate::refusal::{Reason, Refusal};
pub use shoal_protocol::item_numbers::{ItemKind, ItemNumber};
use shoal_protocol::space_names::SpaceSelector;

/// The number of the space `id`, a workspace or a chat.
pub(crate) fn space_number(db: &Read<'_>, id: &SpaceId) -> Result<SpaceNumber> {
    let named = shoal_store::spaces::named(db.state(), id);
    (named.and_then(|named| named.number))
        .ok_or_else(|| anyhow::anyhow!("space {id} has no number"))
}

pub fn next(read: &Read<'_>, id: &SpaceId) -> Result<ItemNumber> {
    let space = space_number(read, id)?;
    Ok(ItemNumber {
        space,
        item: free(read, id, space)?,
    })
}

/// The smallest item number no thread or approval request of the space
/// `id`, numbered `space`, holds: neither one it opened nor one it takes
/// part in.
fn free(read: &Read<'_>, id: &SpaceId, space: SpaceNumber) -> Result<u32> {
    let mut held: Vec<u32> = shoal_store::thread_numbers::numbers_in(read.state(), space).collect();
    held.extend(crate::threads::party_numbers::given_by(read.state(), id));
    held.extend(row::numbers_of(read.state(), space));
    let free = shoal_ids::numbers::smallest_free(held.into_iter().map(u64::from));
    Ok(u32::try_from(free)?)
}

/// Whether an item of `kind` holds `number`.
fn holds(read: &Read<'_>, kind: ItemKind, number: ItemNumber) -> Result<bool> {
    match kind {
        ItemKind::Thread => Ok(opened_holds(read, number) || party_holds(read, number)),
        ItemKind::Approval => Ok(row::holds_number(read.state(), number)),
    }
}

/// Whether a thread opened in the space numbered `number.space` holds
/// `number`.
fn opened_holds(read: &Read<'_>, number: ItemNumber) -> bool {
    shoal_store::thread_numbers::numbered(read.state(), number.space, number.item).is_some()
}

/// Whether the space numbered `number.space` gives a thread it takes part
/// in `number`.
fn party_holds(read: &Read<'_>, number: ItemNumber) -> bool {
    let state = read.state();
    (shoal_store::spaces::with_number(state, number.space))
        .is_some_and(|space| crate::threads::party_numbers::holds(state, &space.id, number.item))
}

/// The kind of the item that holds `number`, if one does.
pub fn held_kind(read: &Read<'_>, number: ItemNumber) -> Result<Option<ItemKind>> {
    for kind in [ItemKind::Thread, ItemKind::Approval] {
        if holds(read, kind, number)? {
            return Ok(Some(kind));
        }
    }
    Ok(None)
}

/// The refusal of `number`, which names no item of `kind`: one naming the
/// right command when it names an item of the other kind, and one naming
/// the space when no space here has its number, as another joined
/// machine's may.
pub fn unknown(read: &Read<'_>, kind: ItemKind, number: ItemNumber) -> Result<anyhow::Error> {
    let other = match kind {
        ItemKind::Thread => ItemKind::Approval,
        ItemKind::Approval => ItemKind::Thread,
    };
    let message = match (holds(read, other, number)?, kind) {
        (true, _) => other.misdirected(number),
        (false, ItemKind::Thread) => format!("unknown thread {}", number.thread()),
        (false, ItemKind::Approval) => format!("unknown approval request {}", number.approval()),
    };
    let numbered = shoal_store::spaces::holds_number(read.state(), number.space);
    Ok(match numbered {
        true => Refusal::new(Reason::NotFound, message).into(),
        false => Refusal::absent(&SpaceSelector::Number(number.space), message).into(),
    })
}

#[cfg(test)]
mod tests;
