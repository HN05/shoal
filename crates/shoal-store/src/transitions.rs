/// What a transition of a record's lifecycle found. The caller decides what
/// each outcome means.
#[must_use]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transition<S> {
    /// The record was in one of the states it moves from, and now holds
    /// the new one.
    Moved,
    /// The record holds this state, which is none of those it moves from.
    Stale(S),
    /// No record has the key.
    Gone,
}
