use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    events::EventKind,
    hub::pool::BlockerEdits,
    progress::{Blocker, KeptProgress, PlanBlocker, RecordedBlocker},
    time::UnixTime,
};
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
    pub(crate) async fn inherit_blocker_edits(
        &self,
        id: &SpaceId,
        edits: BlockerEdits,
        remaining: &[Blocker],
    ) -> Result<()> {
        let added: Vec<_> = remaining
            .iter()
            .filter(|target| edits.reasons.contains_key(&target.to_string()))
            .map(|target| edits.recorded(target))
            .collect();
        if added.is_empty() && edits.ignored_dependencies.is_empty() {
            return Ok(());
        }
        let id = id.clone();
        let now = UnixTime::now();
        self.store
            .write(move |tx| {
                let before = rows::stored(&tx.state(), &id)
                    .map(|(plan, _)| plan)
                    .unwrap_or_default();
                let plan = before.clone().inherit(added, edits)?;
                if plan == before {
                    return Ok(());
                }
                write_carried(tx, &id, &plan, &before.blockers, now)
            })
            .await
    }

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

impl Plan {
    fn inherit(mut self, added: Vec<RecordedBlocker>, edits: BlockerEdits) -> Result<Self> {
        self.ignored_dependencies.extend(edits.ignored_dependencies);
        for blocker in added {
            self = self.with_blocker(blocker, None)?.0;
        }
        Ok(self)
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
    write_carried(tx, id, &plan, &[], progress.updated_at)
}

fn write_carried(
    tx: &Write<'_>,
    id: &SpaceId,
    plan: &Plan,
    previous: &[PlanBlocker],
    updated_at: UnixTime,
) -> Result<()> {
    rows::write(tx, id, plan, updated_at);
    for blocker in &plan.blockers {
        if previous.contains(blocker) {
            continue;
        }
        crate::events::record_blocker(tx, id, EventKind::BlockerAdded, &plan.event(blocker, None))?;
    }
    crate::events::record_progress(tx, id, &plan.progress(updated_at))
}
