use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    events::BlockerEvent,
    progress::{PlanBlocker, PlanStep, RecordedBlocker, StepNumber},
};

use super::Plan;
use crate::{follow_ups::FollowUp, notifications::AlertKind};

#[derive(Debug, Default)]
pub(super) struct Followed {
    pub moved: Vec<Moved>,
    pub dropped: Vec<BlockerEvent>,
}

#[derive(Debug, PartialEq)]
pub(super) struct Moved {
    pub blocker: RecordedBlocker,
    pub from: String,
    pub to: StepNumber,
    pub name: String,
}

/// A plan tool that writes the whole list keys no step, so only the place tells
/// a rename from a replacement: in a plan of as many steps, the step at the
/// same place has a name `before` lacks, and `after` lacks the old name. A step
/// with a key follows its key instead.
pub(super) fn renames(before: &[PlanStep], after: &[PlanStep]) -> Vec<(String, String)> {
    if before.len() != after.len() {
        return Vec::new();
    }
    let named = |steps: &[PlanStep], name: &str| steps.iter().any(|step| step.name == name);
    (before.iter().zip(after))
        .filter(|(old, new)| old.key.is_none() && new.key.is_none())
        .filter(|(old, new)| !named(after, &old.name) && !named(before, &new.name))
        .map(|(old, new)| (old.name.clone(), new.name.clone()))
        .collect()
}

impl Followed {
    pub(super) fn new(
        before: &Plan,
        after: &Plan,
        moved: Vec<(PlanBlocker, String)>,
        dropped: &[PlanBlocker],
    ) -> Self {
        let moved = (moved.into_iter())
            .filter(|(stored, _)| after.blockers.contains(stored))
            .filter_map(|(stored, from)| {
                let names = |step: &PlanStep| stored.step.as_ref().is_some_and(|it| it.names(step));
                let (to, step) =
                    StepNumber::numbered(&after.steps).find(|(_, step)| names(step))?;
                Some(Moved {
                    blocker: stored.blocker,
                    from,
                    to,
                    name: step.name.clone(),
                })
            })
            .collect();
        let dropped = (dropped.iter())
            .map(|stored| before.event(stored, None))
            .collect();
        Self { moved, dropped }
    }

    /// A blocker that went wakes the agent: it may have to add the blocker
    /// again before its turn ends, or Shoal stops it as idle with nothing that
    /// restores it.
    pub(super) fn told(&self, id: &SpaceId) -> Option<FollowUp> {
        let texts = [
            (!self.dropped.is_empty()).then(|| dropped_text(&self.dropped)),
            (!self.moved.is_empty()).then(|| moved_text(&self.moved)),
        ];
        let text = texts.into_iter().flatten().collect::<Vec<_>>().join("\n");
        if text.is_empty() {
            return None;
        }
        let (id, kind) = (id.clone(), AlertKind::BlockersChanged);
        Some(match self.dropped.is_empty() {
            true => FollowUp::TellAgent(id, kind, text),
            false => FollowUp::WakeAgent(id, kind, text),
        })
    }
}

/// A step name and a reason take up to 512 bytes each, so a plan of many
/// dropped steps would otherwise outgrow what an agent receives at once, and
/// lose its wake.
pub(super) const MAX_LISTED: usize = 5;

fn dropped_text(dropped: &[BlockerEvent]) -> String {
    let lines = dropped.iter().map(|event| {
        let step = event.step.as_deref().unwrap_or_default();
        let blocker = &event.blocker;
        format!(
            "- {}, {}, on \"{step}\": `shoal progress --add-blocker {} --step <number> \
             --reason <reason>`",
            blocker.cause(),
            blocker.reason,
            blocker.target
        )
    });
    listed(
        "Your plan dropped steps that had blockers, and the blockers went with them. Add \
         each that still holds back work to the step it holds back:",
        lines,
        "`shoal log` lists each blocker removed",
    )
}

fn moved_text(moved: &[Moved]) -> String {
    let lines = moved.iter().map(
        |Moved {
             blocker,
             from,
             to,
             name,
         }| {
            format!(
                "- {}, {}, from \"{from}\" to step {to}, \"{name}\": `shoal progress \
                 --remove-blocker {} --step {to}`",
                blocker.cause(),
                blocker.reason,
                blocker.target
            )
        },
    );
    listed(
        "Your plan renamed steps that had blockers, and the blockers moved with them. Take \
         off each whose step is new work instead:",
        lines,
        "`shoal progress` shows each step's blockers",
    )
}

fn listed(heading: &str, lines: impl ExactSizeIterator<Item = String>, rest: &str) -> String {
    let more = lines.len().saturating_sub(MAX_LISTED);
    let mut text = String::from(heading);
    for line in lines.take(MAX_LISTED) {
        text += "\n";
        text += &line;
    }
    if more > 0 {
        text += &format!("\n- {more} more; {rest}.");
    }
    text
}

#[cfg(test)]
mod tests;
