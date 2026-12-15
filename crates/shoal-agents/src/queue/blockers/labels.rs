use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    progress::{Progress, RecordedBlocker, removed_blocker},
    state::BlockerKind,
};
use shoal_store::State;

use super::{Directory, elsewhere::Found, launch_name};
use crate::{Agents, daemon::Daemon};

impl Agents {
    pub async fn label_removed_blockers(
        &self,
        daemon: &dyn Daemon,
        dependent: &SpaceId,
        progress: &mut Option<Progress>,
    ) {
        let Some(progress) = progress else { return };
        let directory = Directory::new(daemon);
        let state = self.store.state();
        let dependent = shoal_store::spaces::shown(&state, dependent);
        for blocker in &mut progress.blockers {
            if removed(self.records.spaces(), &state, &directory, blocker).await {
                blocker.name = removed_blocker(&dependent, &blocker.target);
            }
        }
        for (index, step) in progress.steps.iter_mut().enumerate() {
            for blocker in &mut step.blockers {
                if removed(self.records.spaces(), &state, &directory, blocker).await {
                    blocker.name = format!(
                        "removed before completion. Release with shoal progress --space {dependent} --step {} --remove-blocker {}",
                        index + 1,
                        blocker.target
                    );
                }
            }
        }
    }
}

pub(super) async fn removed(
    spaces: &dyn crate::daemon::SpaceRecords,
    state: &State,
    directory: &Directory<'_>,
    blocker: &RecordedBlocker,
) -> bool {
    match blocker.kind {
        BlockerKind::Launch => launch_name(state, &blocker.target).is_none(),
        BlockerKind::Space => {
            let id = SpaceId::from(blocker.target.clone());
            shoal_store::spaces::facts(state, &id).is_none()
                && matches!(
                    directory.blocker(spaces, state, &id).await,
                    Ok(Found::Nowhere)
                )
        }
        _ => false,
    }
}
