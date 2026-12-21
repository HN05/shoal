/// The caller decides what each outcome means.
#[must_use]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transition<S> {
    Moved,
    Stale(S),
    Gone,
}
