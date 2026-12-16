use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::hub::notices::{Notice, NoticeId};
use shoal_store::{State, Write};

use super::cursor::{self, Channel, Cursor, CursorKind, CursorWriter};

pub(crate) fn take_over(tx: &Write<'_>, space: &SpaceId, from: &MemberId, through: u64) {
    let channel = Channel::TakenOver(space.clone(), from.clone());
    cursor::save(
        tx,
        Cursor {
            channel,
            number: through,
        },
    );
}

pub(crate) fn resume(tx: &Write<'_>, space: &SpaceId, owner: &MemberId) {
    let channel = Channel::TakenOver(space.clone(), owner.clone());
    tx.remove(&CursorWriter::new(), &channel.key());
}

pub(crate) struct FormerOwner {
    pub(crate) through: u64,
    pub(crate) issued: Option<u64>,
}

pub(super) fn former_owner(state: &State, id: &NoticeId, notice: &Notice) -> Option<FormerOwner> {
    let Notice::Threads { opener, order, .. } = notice else {
        return None;
    };
    let channel = Channel::TakenOver(opener.clone(), id.sender.clone());
    let through = state.get::<CursorKind>(&channel.key())?.number;
    let issued = match order {
        None => Some(id.number),
        Some(order) => state
            .all::<CursorKind>()
            .find_map(|row| match &row.channel {
                Channel::Reserved(space, original)
                    if row.number == *order && space == opener && original.sender == id.sender =>
                {
                    Some(original.number)
                }
                _ => None,
            }),
    };
    Some(FormerOwner { through, issued })
}

#[cfg(test)]
mod tests;
