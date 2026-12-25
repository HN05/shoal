//! The wrapper names the space by its number in the lines it prints once its
//! agent stops, when it can make no new connection to look the number up.
use shoal_ids::space_ids::SpaceNumber;

use super::outcome::Step;
use crate::protocol::Control;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Numbering {
    Unheard,
    Known(SpaceNumber),
}

impl Numbering {
    /// The number goes with a control rather than on its own, so a line the
    /// wrapper prints after that control names it.
    pub fn tell(self, current: Option<SpaceNumber>, mut steps: Vec<Step>) -> (Self, Vec<Step>) {
        let Self::Known(known) = self else {
            return (self, steps);
        };
        let changed = current.filter(|current| *current != known);
        let first = steps.iter().position(Step::sends_control);
        let (Some(number), Some(first)) = (changed, first) else {
            return (self, steps);
        };
        steps.insert(first, Step::Send(Control::Renumbered { number }));
        (Self::Known(number), steps)
    }
}
