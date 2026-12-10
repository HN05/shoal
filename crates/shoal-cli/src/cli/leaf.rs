use crate::client::output::Output;

#[cfg(test)]
mod tests;

pub(in crate::cli) trait LeafCommand {
    /// Its subcommand path, such as `["approvals", "withdraw"]`, which names
    /// its arguments in refusals and its pins.
    const PATH: &'static [&'static str];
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
