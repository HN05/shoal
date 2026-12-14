//! What a change of the plan does to the blockers of its steps: a blocker
//! follows a step that a plan written whole renamed, and the agent hears of
//! each blocker that moved to a renamed step or went with its step.
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    events::BlockerEvent,
    progress::{PlanBlocker, PlanStep, RecordedBlocker, StepNumber},
};

use super::Plan;
use crate::{follow_ups::FollowUp, notifications::AlertKind};

/// The step blockers a change of the plan moved or dropped.
#[derive(Debug, Default)]
pub(super) struct Followed {
    pub moved: Vec<Moved>,
    /// Each with the name of the step it went with.
    pub dropped: Vec<BlockerEvent>,
}

/// A blocker that moved from the step named `from` to the step `to`, which
/// renamed it.
#[derive(Debug, PartialEq)]
pub(super) struct Moved {
    pub blocker: RecordedBlocker,
    pub from: String,
    pub to: StepNumber,
    pub name: String,
}

/// Each step of `before` that `after` renamed, as its old name and its new
/// one. A plan tool that writes the whole list keys no step, so only the
/// place tells a rename from a replacement: in a plan of as many steps, the
/// step at the same place has a name `before` lacks, and `after` lacks the
/// old name. A step with a key follows its key instead.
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
    /// What the change of `before` into `after` did to the step blockers:
    /// those `moved` to a renamed step, each with its step's old name, that
    /// `after` keeps, and those `dropped`.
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

    /// What the agent of the space `id` hears, none when no blocker moved
    /// or went. A blocker that went wakes the agent: it may have to add the
    /// blocker again before its turn ends, or Shoal stops it as idle with
    /// nothing that restores it.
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

/// The most blockers a notice lists of each change. A step name and a
/// reason take up to 512 bytes each, so a plan of many dropped steps would
/// otherwise outgrow what an agent receives at once, and lose its wake.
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

/// `heading`, then the first [`MAX_LISTED`] of `lines`, and how many more
/// there are, which `rest` says where to read.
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
