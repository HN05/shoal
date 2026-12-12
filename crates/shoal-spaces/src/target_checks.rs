use crate::model::Space;
use shoal_ids::space_ids::SpaceId;
pub use shoal_protocol::target_checks::*;
use shoal_selectors::Selector;
use std::collections::HashSet;

#[derive(Debug, Default)]
pub struct Facts {
    /// The spaces where work other than the caller's own execution runs,
    /// which a setup must leave running.
    pub busy: Option<HashSet<SpaceId>>,
    pub sessions: HashSet<SpaceId>,
    pub directories: HashSet<SpaceId>,
}

impl Facts {
    pub fn judge(&self, check: TargetCheck, space: &Space) -> Verdict {
        match check.judge(space) {
            Verdict::Needs(Observation::OtherExecutions) if self.busy.is_none() => {
                Verdict::Needs(Observation::OtherExecutions)
            }
            Verdict::Needs(Observation::OtherExecutions)
                if self
                    .busy
                    .as_ref()
                    .is_some_and(|ids| ids.contains(&space.id)) =>
            {
                let number = space.number;
                Verdict::Refused(
                    StateReason::Busy,
                    anyhow::anyhow!(
                        "workspace {space} runs work; setup runs once it ends, which shoal stop {number} does",
                        number = Selector::from(number)
                    ),
                )
            }
            Verdict::Needs(Observation::OtherExecutions) => Verdict::Accepted,
            Verdict::Needs(Observation::Session) => observed(self.sessions.contains(&space.id)),
            Verdict::Needs(Observation::Directory) => {
                observed(self.directories.contains(&space.id))
            }
            verdict => verdict,
        }
    }
}

fn observed(found: bool) -> Verdict {
    if found {
        Verdict::Accepted
    } else {
        Verdict::Lacking(None)
    }
}

#[cfg(test)]
mod tests;
