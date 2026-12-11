use shoal_protocol::progress::{Progress, RecordedBlocker};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanCard {
    pub summary: String,
    pub steps: Vec<PlanStep>,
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
    Current,
    Blocked,
    Pending,
}

pub(crate) fn card(progress: &Progress) -> Option<PlanCard> {
    if progress.steps.is_empty() && progress.blockers.is_empty() {
        return None;
    }
    let steps = (progress.numbered_steps())
        .map(|(number, step)| {
            let state = if step.done {
                StepState::Done
            } else if !step.blockers.is_empty() {
                StepState::Blocked
            } else if progress.current == Some(number) {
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
