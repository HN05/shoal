use super::{Record, Stop};
use crate::state::AgentState;
use shoal_protocol::agent_ends::EndCause;

pub trait StopExt {
    fn of(record: &Record, at: Option<crate::time::UnixTime>) -> Self;

    fn describe(&self) -> String;
}

impl StopExt for Stop {
    fn of(record: &Record, at: Option<crate::time::UnixTime>) -> Self {
        Self {
            cause: record.cause.clone(),
            at,
        }
    }

    fn describe(&self) -> String {
        let at = self
            .at
            .map(|at| format!(" at {}", at.local_minutes()))
            .unwrap_or_default();
        let reason = (self.cause.as_ref())
            .map(|cause| format!(" ({cause})"))
            .unwrap_or_default();
        format!("This session stopped{at}{reason}; its subagents and background commands ended.")
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Ending<'a> {
    pub stop: Option<&'a Stop>,
    pub turn: Option<AgentState>,
    /// Its next task, which takes the place of the unfinished turn.
    pub prompt: Option<&'a str>,
}

impl Ending<'_> {
    /// Its next task ahead of `handoff`.
    pub fn with_prompt(self, handoff: Option<&str>) -> Option<String> {
        let told: Vec<&str> = [self.prompt, handoff].into_iter().flatten().collect();
        (!told.is_empty()).then(|| told.join("\n\n"))
    }

    pub fn mid_turn(self) -> bool {
        self.prompt.is_none() && !idle(self.turn)
    }
}

const OOM_ADVICE: &str = "Use less memory, such as by running builds through `shoal run`.";

pub fn resumed_prompt(ending: Ending<'_>, handoff: Option<&str>) -> Option<String> {
    let oom = (ending.stop).filter(|stop| stop.cause == Some(EndCause::OomKill));
    let told = match (ending.mid_turn(), ending.stop) {
        (true, stop) => {
            let stop = stop.map(|stop| format!("{} ", stop.describe()));
            let advice = oom.map(|_| format!("{OOM_ADVICE} "));
            let next = "Continue working on the unfinished assignment from where you left off.";
            Some(format!(
                "{}{}{next}",
                stop.unwrap_or_default(),
                advice.unwrap_or_default()
            ))
        }
        (false, _) => oom.map(|stop| format!("{} {OOM_ADVICE}", stop.describe())),
    };
    let told = ending.prompt.map(str::to_owned).or(told);
    match (told, handoff) {
        (Some(told), Some(handoff)) => Some(format!("{told}\n\n{handoff}")),
        (told, handoff) => told.or_else(|| handoff.map(str::to_owned)),
    }
}

pub(super) fn idle(turn: Option<AgentState>) -> bool {
    turn == Some(AgentState::Idle)
}
