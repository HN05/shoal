use crate::client::output::Output;
pub(in crate::cli) use crate::client::output::schemas::Effect;

mod pinned;
#[cfg(test)]
mod tests;

pub(in crate::cli) use pinned::{effect_of, outputs};

pub(in crate::cli) trait LeafCommand {
    /// Its subcommand path, such as `["approvals", "withdraw"]`, which names
    /// its arguments in refusals and its pins.
    const PATH: &'static [&'static str];
    const EFFECT: Effect;
    /// Whether its `--yes` answered its confirmations; none for a command
    /// without one.
    fn answer(&self) -> Option<bool> {
        None
    }
    /// What it prints: its whole output, or each line of a stream. A
    /// command that prints several types declares an untagged enum of them.
    type Output: Output;
}

pub(in crate::cli) trait Prints<T>: LeafCommand {
    fn printed(value: T) -> Self::Output;
}

impl<C: LeafCommand, T: Into<C::Output>> Prints<T> for C {
    fn printed(value: T) -> C::Output {
        value.into()
    }
}
