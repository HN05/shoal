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

fn intervals<'a>(state: &'a State, space: &SpaceId, member: &MemberId) -> &'a [(u64, u64)] {
    let key = Channel::Diverged(space.clone(), member.clone(), Vec::new()).key();
    match state.get::<CursorKind>(&key).map(|row| &row.channel) {
        Some(Channel::Diverged(_, _, ranges)) => ranges,
        _ => &[],
    }
}

pub(crate) fn returning(
    tx: &Write<'_>,
    space: &SpaceId,
    member: &MemberId,
    last_issued_notice: u64,
) {
    let active = Channel::TakenOver(space.clone(), member.clone());
    let state = tx.state();
    let Some(cutoff) = state.get::<CursorKind>(&active.key()) else {
        return;
    };
    if last_issued_notice > cutoff.number {
        let mut ranges = intervals(&state, space, member).to_vec();
        ranges.push((cutoff.number, last_issued_notice));
        let channel = Channel::Diverged(space.clone(), member.clone(), ranges);
        cursor::save(
            tx,
            Cursor {
                channel,
                number: last_issued_notice,
            },
        );
    }
}

pub(crate) fn rejected_after(
    active: Option<u64>,
    ranges: &[(u64, u64)],
    issued: Option<u64>,
) -> Option<u64> {
    let previous = ranges
        .iter()
        .find(|&&(start, end)| issued.is_none_or(|number| start < number && number <= end));
    previous.map(|&(start, _)| start).or(active)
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
    let active = state
        .get::<CursorKind>(&channel.key())
        .map(|row| row.number);
    let ranges = intervals(state, opener, &id.sender);
    if active.is_none() && ranges.is_empty() {
        return None;
    }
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
    let through = rejected_after(active, ranges, issued)?;
    Some(FormerOwner { through, issued })
}

#[cfg(test)]
mod tests;
