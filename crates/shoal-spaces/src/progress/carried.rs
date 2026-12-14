use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::events::EventKind;
use shoal_protocol::progress::KeptProgress;
use shoal_store::{State, Write};

use super::{Plan, rows};
use crate::Spaces;

pub(crate) fn blocked_plan(state: &State, id: &SpaceId) -> Option<Box<KeptProgress>> {
    let (plan, updated_at) = rows::stored(state, id)?;
    if plan.blockers.is_empty()
        && plan.issue_waits.is_empty()
        && plan.ignored_dependencies.is_empty()
    {
        return None;
    }
    Some(Box::new(KeptProgress {
        status: plan.status,
        steps: plan.steps,
        blockers: plan.blockers,
        issue_waits: plan.issue_waits,
        ignored_dependencies: plan.ignored_dependencies,
        updated_at,
    }))
}

impl Spaces {
    pub(crate) async fn restore_progress(
        &self,
        id: &SpaceId,
        progress: Option<&KeptProgress>,
    ) -> Result<()> {
        let Some(progress) = progress.cloned() else {
            return Ok(());
        };
        let id = id.clone();
        self.store.write(move |tx| restore(tx, &id, progress)).await
    }
}

fn restore(tx: &Write<'_>, id: &SpaceId, progress: KeptProgress) -> Result<()> {
    let plan = Plan {
        status: progress.status,
        steps: progress.steps,
        blockers: progress.blockers,
        issue_waits: progress.issue_waits,
        ignored_dependencies: progress.ignored_dependencies,
    };
    rows::write(tx, id, &plan, progress.updated_at);
    for blocker in &plan.blockers {
        crate::events::record_blocker(tx, id, EventKind::BlockerAdded, &plan.event(blocker, None))?;
    }
    crate::events::record_progress(tx, id, &plan.progress(progress.updated_at))
}
