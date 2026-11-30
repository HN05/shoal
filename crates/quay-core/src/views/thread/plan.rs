//! The plan card: the steps a space's agent reports with `shoal progress`.
use shoal_protocol::progress::{Progress, RecordedBlocker};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanCard {
    /// Such as `2 of 5 done`.
    pub summary: String,
    pub steps: Vec<PlanStep>,
    /// What blocks the whole space, each with its reason.
    pub blockers: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanStep {
    pub name: String,
    pub state: StepState,
    pub blockers: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepState {
    Done,
    /// The step under way.
    Current,
    Blocked,
    Pending,
}

/// The card of `progress`, while it has steps or blockers.
pub(crate) fn card(progress: &Progress) -> Option<PlanCard> {
    if progress.steps.is_empty() && progress.blockers.is_empty() {
        return None;
    }
    let steps = (progress.steps.iter().enumerate())
        .map(|(index, step)| {
            let state = if step.done {
                StepState::Done
            } else if !step.blockers.is_empty() {
                StepState::Blocked
            } else if progress.current == Some(index) {
                StepState::Current
            } else {
                StepState::Pending
            };
            PlanStep {
                name: step.name.clone(),
                state,
                blockers: step.blockers.iter().map(blocker).collect(),
            }
        })
        .collect();
    Some(PlanCard {
        summary: format!("{} of {} done", progress.done(), progress.steps.len()),
        steps,
        blockers: progress.blockers.iter().map(blocker).collect(),
    })
}

fn blocker(blocker: &RecordedBlocker) -> String {
    format!("{}: {}", blocker.name, blocker.reason)
}
