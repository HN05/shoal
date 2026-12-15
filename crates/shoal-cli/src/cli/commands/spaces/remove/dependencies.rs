use std::collections::HashMap;

use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    hub::pool::PoolAnswer,
    model::{Everywhere, HiddenSpaces},
    progress::{Blocker, Progress, ProgressChange, StepNumber},
    protocol::SpaceChange,
    reach::Question,
    removal::SpaceRemovalCheck,
    space_names::SpaceSelector,
    state::BlockerKind,
};

use crate::{
    cli::{context::Context, ui},
    client::{progress, spaces},
};

#[derive(Default)]
pub(super) struct Releases(Vec<Wait>);

struct Wait {
    dependent: SpaceId,
    target: SpaceId,
    step: Option<StepNumber>,
    label: String,
}

impl Releases {
    pub(super) async fn offer(
        ctx: &Context,
        checks: &[SpaceRemovalCheck],
        pooled: &[PoolAnswer],
        yes: bool,
    ) -> Result<Self> {
        if yes || !ctx.interactive() {
            return Ok(Self::default());
        }
        let listed =
            spaces::everywhere(&ctx.paths, true, HiddenSpaces::Left, Question::Control).await;
        let spaces = match listed {
            Ok(spaces) => spaces,
            Err(error) => {
                eprintln!("warning: cannot list dependent spaces: {error:#}");
                return Ok(Self::default());
            }
        };
        let mut targets = HashMap::new();
        for check in checks {
            targets.insert(&check.space.id, check.space.name.as_str());
            for child in &check.children {
                targets.insert(&child.id, child.name.as_str());
            }
        }
        for entry in pooled {
            let space = &entry.space.space;
            targets.insert(&space.id, space.name.as_str());
        }
        let plan = Self::direct(&spaces, &targets);
        if plan.has_waits() {
            let labels = plan
                .0
                .iter()
                .map(|wait| wait.label.as_str())
                .collect::<Vec<_>>();
            let question = format!("{}\nRelease these waits after removal?", labels.join("\n"));
            if ui::offer(ctx, &question)? {
                return Ok(plan);
            }
        }
        Ok(Self::default())
    }

    fn direct(spaces: &Everywhere, targets: &HashMap<&SpaceId, &str>) -> Self {
        let mut plan = Self::default();
        let mut include = |id: &SpaceId, label: String, progress: &Option<Progress>| {
            if let Some(progress) = progress
                && spaces.controls(id)
                && !targets.contains_key(id)
            {
                plan.collect(id, &label, progress, targets);
            }
        };
        for space in spaces.here.iter() {
            include(
                &space.id,
                format!("{} ({})", SpaceSelector::Number(space.number), space.name),
                &space.progress,
            );
        }
        if let Some(view) = &spaces.elsewhere {
            for listed in view.directory.spaces.iter().chain(&view.directory.pooled) {
                let space = &listed.space;
                include(
                    &space.id,
                    format!("{} ({})", SpaceSelector::Number(space.number), space.name),
                    &space.progress,
                );
            }
        }
        plan
    }

    fn collect(
        &mut self,
        id: &SpaceId,
        label: &str,
        progress: &Progress,
        targets: &HashMap<&SpaceId, &str>,
    ) {
        let steps = progress
            .numbered_steps()
            .map(|(number, step)| (Some(number), &step.blockers));
        for (step, blockers) in std::iter::once((None, &progress.blockers)).chain(steps) {
            for blocker in blockers {
                if !matches!(blocker.kind, BlockerKind::Space | BlockerKind::Launch) {
                    continue;
                }
                let target = SpaceId::from(blocker.target.clone());
                if let Some(name) = targets.get(&target) {
                    let suffix = step
                        .map(|number| format!(" step {number}"))
                        .unwrap_or_default();
                    self.0.push(Wait {
                        dependent: id.clone(),
                        target,
                        step,
                        label: format!("{label}{suffix} waits for {name}"),
                    });
                }
            }
        }
    }

    pub(super) fn has_waits(&self) -> bool {
        !self.0.is_empty()
    }

    pub(super) async fn apply(&self, ctx: &Context, removed: &SpaceId) {
        for wait in self.0.iter().filter(|wait| &wait.target == removed) {
            if let Err(error) = wait.release(ctx).await {
                eprintln!(
                    "warning: could not release wait ({}): {error:#}",
                    wait.label
                );
            }
        }
    }
}

impl Wait {
    async fn release(&self, ctx: &Context) -> Result<()> {
        let space = SpaceSelector::id(&self.dependent);
        if let Some(step) = self.step {
            let change = ProgressChange::RemoveBlocker {
                blocker: Blocker::Space(self.target.to_string()),
                step: Some(step),
            };
            progress::set(space, change).send(&ctx.paths).await?;
        } else {
            let change = SpaceChange {
                remove_blocker: vec![self.target.to_string()],
                ..Default::default()
            };
            spaces::set_space(space, change).send(&ctx.paths).await?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
