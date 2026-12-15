use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    hub::pool::PooledTask,
    progress::{Progress, removed_blocker},
    state::BlockerKind,
};
use shoal_store::State;

use crate::directory::{records, space_claims};

pub(super) fn progress(state: &State, task: &PooledTask) -> Option<Progress> {
    let mut progress = task.progress()?;
    for blocker in &mut progress.blockers {
        if blocker.kind == BlockerKind::Space
            && removed(state, &SpaceId::from(blocker.target.clone()))
        {
            blocker.name = removed_blocker(
                &shoal_protocol::space_names::SpaceSelector::Number(task.number),
                &blocker.target,
            );
        }
    }
    Some(progress)
}

fn removed(state: &State, target: &SpaceId) -> bool {
    records::owner(state, target).is_none()
        && space_claims::claimant(state, target).is_none()
        && super::records::entry_of(state, target).is_none()
        && !records::completed_removal(state, target)
}
