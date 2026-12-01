//! The questions the daemon asks of a request's sender, whose answers decide
//! what the request may do and how. Each states its rule once, so no site
//! rebuilds it from whether a caller is present.
use super::Caller;

/// The sender of a request, a scoped caller or the user, as the questions
/// that decide its request see it.
pub trait Requester: Copy {
    /// Whether a configured approval holds its requests: a scoped caller's
    /// wait for one, and the user's never do.
    fn takes_approvals(self) -> bool;

    /// Whether its request for a lease whose setting `required` says it
    /// needs approval waits for one.
    fn needs_approval(self, required: bool) -> bool {
        required && self.takes_approvals()
    }
}

impl Requester for Option<&Caller> {
    fn takes_approvals(self) -> bool {
        self.is_some()
    }
}

#[cfg(test)]
mod tests;
