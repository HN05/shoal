use anyhow::{Context, Result, ensure};
use shoal_daemon_base::{
    blockers::{LaunchWaits, Target},
    signals::Wake,
};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    alerts::AlertKind,
    events::{BlockerEvent, EventKind},
    hub::pool::BlockerEdits,
    progress::{Blocker, Progress, RecordedBlocker},
    state::BlockerKind,
    time::UnixTime,
};
use shoal_store::Write;

use super::{Plan, blockers::Named, stored};
use crate::{
    daemon::Records,
    follow_ups::{FollowUp, FollowUps},
};

#[derive(Default)]
pub(crate) struct Edit {
    pub add: Vec<RecordedBlocker>,
    pub remove: Vec<Named>,
    pub external: bool,
}

struct Edited {
    plan: Plan,
    launch: LaunchWaits,
    events: Vec<(EventKind, BlockerEvent)>,
}

pub(crate) fn include_launch(
    progress: &mut Option<Progress>,
    launch: &LaunchWaits,
    started: UnixTime,
) {
    if launch.targets.is_empty() {
        return;
    }
    let progress = progress.get_or_insert_with(|| Plan::default().progress(started));
    append_targets(progress, launch);
}

fn append_targets(progress: &mut Progress, launch: &LaunchWaits) {
    for (kind, target) in &launch.targets {
        if progress
            .blockers
            .iter()
            .any(|blocker| blocker.kind == *kind && blocker.target == *target)
        {
            continue;
        }
        progress.blockers.push(RecordedBlocker {
            kind: *kind,
            target: target.clone(),
            name: target.clone(),
            reason: if launch.automatic(target) {
                "blocks an assigned issue"
            } else {
                "holds the launch"
            }
            .into(),
            lookup_failed: None,
        });
    }
}

fn visible(plan: &Plan, launch: &LaunchWaits, now: UnixTime) -> Progress {
    let mut progress = plan.progress(now);
    append_targets(&mut progress, launch);
    progress
}

impl Plan {
    fn remove_space_blocker(&mut self, target: &Target, launch: &LaunchWaits) {
        let (kind, url) = target;
        self.blockers.retain(|stored| {
            stored.step.is_some() || stored.blocker.kind != *kind || stored.blocker.target != *url
        });
        if matches!(kind, BlockerKind::Issue | BlockerKind::Pr)
            && (launch.targets.contains(target)
                || self
                    .issue_waits
                    .values()
                    .any(|group| group.contains(target)))
        {
            self.ignored_dependencies.insert(url.clone());
        }
    }
}

impl crate::Spaces {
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
                let mut plan = stored(&tx.state(), &id)
                    .map(|(plan, _)| plan)
                    .unwrap_or_default();
                plan.ignored_dependencies.extend(edits.ignored_dependencies);
                for blocker in added {
                    plan = plan.with_blocker(blocker, None)?.0;
                }
                super::rows::write(tx, &id, &plan, now);
                Ok(())
            })
            .await
    }
}

impl Edit {
    fn decide(self, mut plan: Plan, launch: &LaunchWaits) -> Result<Edited> {
        let before = visible(&plan, launch, UnixTime::EPOCH);
        let mut removed = Vec::new();
        let mut events = Vec::new();
        for named in self.remove {
            let blocker = before
                .blockers
                .iter()
                .find(|blocker| named.matches(blocker))
                .context("no such blocker. Check shoal progress for the space")?;
            let target = (blocker.kind, blocker.target.clone());
            if removed.contains(&target) {
                continue;
            }
            plan.remove_space_blocker(&target, launch);
            removed.push(target);
            events.push((
                EventKind::BlockerRemoved,
                BlockerEvent {
                    blocker: blocker.clone(),
                    step: None,
                    cleared: None,
                },
            ));
        }
        let waits = std::mem::take(&mut plan.issue_waits);
        plan.issue_waits = plan.effective_waits(waits);
        for blocker in self.add {
            let (after, added) = plan.with_blocker(blocker, None)?;
            plan = after;
            events.push((EventKind::BlockerAdded, plan.event(&added, None)));
        }
        Ok(Edited {
            plan,
            launch: launch.without(&removed),
            events,
        })
    }

    fn follow_launches(
        &mut self,
        state: &shoal_store::State,
        queue: &dyn crate::daemon::QueueRecords,
        id: &SpaceId,
    ) -> Result<()> {
        for blocker in &mut self.add {
            if blocker.kind == BlockerKind::Launch
                && let Some(space) = queue.launch_space(state, &blocker.target)
            {
                blocker.kind = BlockerKind::Space;
                blocker.target = space.to_string();
                blocker.name = blocker.target.clone();
            }
            ensure!(
                blocker.kind != BlockerKind::Space || blocker.target != id.as_str(),
                "a space cannot block itself"
            );
        }
        Ok(())
    }

    pub(crate) fn store(
        mut self,
        tx: &Write<'_>,
        records: &dyn Records,
        id: &SpaceId,
        now: UnixTime,
    ) -> Result<FollowUps> {
        let state = tx.state();
        let launch = records.queue().launch_waits(&state, id);
        let before = stored(&state, id).map(|(plan, _)| plan).unwrap_or_default();
        let external = self.external;
        self.follow_launches(&state, records.queue(), id)?;
        let edited = self.decide(before.clone(), &launch)?;
        if edited.plan == before && edited.launch == launch {
            return Ok(FollowUps::default());
        }
        let was_blocked = visible(&before, &launch, now).blocked();
        let progress = visible(&edited.plan, &edited.launch, now);
        if edited.launch != launch {
            records.queue().retain_waits(tx, id, edited.launch)?;
        }
        super::rows::write(tx, id, &edited.plan, now);
        crate::starts::waiting::update_blockers(tx, id, &progress.blockers);
        let follow = super::journal(tx, id, was_blocked, &progress, &edited.events)?
            .and(FollowUps::wake(Wake::Agents));
        if external && has_agent(&state, records, id)? {
            let message = change_message(&progress);
            return Ok(follow.then(FollowUp::TellAgent(
                id.clone(),
                AlertKind::BlockersChanged,
                message,
            )));
        }
        Ok(follow)
    }
}

fn has_agent(state: &shoal_store::State, records: &dyn Records, id: &SpaceId) -> Result<bool> {
    Ok(!records.executions().running_agents(state, id)?.is_empty()
        || records.turns().agent_record(state, id)?.asleep.is_some())
}

fn change_message(progress: &Progress) -> String {
    let mut message = String::from("Your space's blockers changed.");
    for blocker in &progress.blockers {
        message.push_str(&format!("\n- {} ({})", blocker.target, blocker.reason));
    }
    message.push_str(if progress.blocked() {
        "\nShoal waits for the blockers to clear after this turn."
    } else {
        " Your work can continue."
    });
    message
}

pub fn opened_chat(tx: &Write<'_>, entry: &str, chat: &SpaceId) {
    for (id, (mut plan, updated)) in super::rows::every(&tx.state()) {
        let mut changed = false;
        for stored in &mut plan.blockers {
            let blocker = &mut stored.blocker;
            if blocker.kind == BlockerKind::Launch && blocker.target == entry {
                blocker.kind = BlockerKind::Space;
                blocker.target = chat.to_string();
                blocker.name = chat.to_string();
                changed = true;
            }
        }
        if changed {
            super::rows::write(tx, &id, &plan, updated);
        }
    }
}

#[cfg(test)]
mod tests;
