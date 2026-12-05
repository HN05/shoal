//! The space's number as a connected execution's wrapper knows it. The
//! wrapper names the space by it in the lines it prints once its agent
//! stops, when it can make no new connection to look the number up.
use shoal_ids::space_ids::SpaceNumber;

use super::outcome::Step;
use crate::protocol::Control;

/// What the wrapper knows of its space's number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Numbering {
    /// The wrapper reads no [`Control::Renumbered`], as one of an older
    /// release does.
    Unheard,
    /// The wrapper names the space by this number; none for a wrapper that
    /// reattached, whose number an earlier daemon gave.
    Known(Option<SpaceNumber>),
}

impl Numbering {
    /// `steps`, with [`Control::Renumbered`] before the first that sends the
    /// wrapper a control when the space's `current` number is not the one
    /// the wrapper knows, and what the wrapper knows after them. The number
    /// goes with a control rather than on its own, so a line the wrapper
    /// prints after that control names it.
    pub fn tell(self, current: Option<SpaceNumber>, mut steps: Vec<Step>) -> (Self, Vec<Step>) {
        let Self::Known(known) = self else {
            return (self, steps);
        };
        let changed = current.filter(|current| known != Some(*current));
        let first = steps.iter().position(Step::sends_control);
        let (Some(number), Some(first)) = (changed, first) else {
            return (self, steps);
        };
        steps.insert(first, Step::Send(Control::Renumbered { number }));
        (Self::Known(Some(number)), steps)
    }
}
