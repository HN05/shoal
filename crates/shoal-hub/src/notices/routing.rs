use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::hub::{notices::Fallback, routing::Told};
use shoal_store::State;

use crate::{directory, members, pool};

pub(crate) fn event_target(
    state: &State,
    own: &MemberId,
    sender: &MemberId,
    told: &mut Told,
    fallback: &mut Fallback,
    next: Option<SpaceId>,
) -> Option<MemberId> {
    let target = next.and_then(|next| {
        let above = pool::above_unrecorded(state, &next);
        let owner = if told.exact && above != told.above {
            None
        } else if above.is_root() {
            Some(own.clone())
        } else {
            directory::records::owner_seen_by(state, &above, own)
        };
        owner
            .filter(|id| members::admitted(state, id))
            .map(|target| (above, target))
    });
    if let Some((above, target)) = target {
        told.above = above;
        return Some(target);
    }
    if *fallback == Fallback::User && members::admitted(state, sender) {
        told.above = SpaceId::root();
        told.exact = false;
        told.for_user = true;
        *fallback = Fallback::Log;
        return Some(sender.clone());
    }
    None
}
