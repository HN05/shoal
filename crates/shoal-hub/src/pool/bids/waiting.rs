use tokio::time::Instant;

/// How a bid's call waits while its window stays open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Waiting {
    /// Until the window closes at this instant, then arbitrate again.
    Arbitrate(Instant),
    /// Until this instant, the most the call waits, then answer that the
    /// bid is pending.
    Pending(Instant),
}

impl Waiting {
    pub(super) fn until(self) -> Instant {
        match self {
            Self::Arbitrate(at) | Self::Pending(at) => at,
        }
    }
}

/// How a bid's call waits at `now` for a window that closes at `closing`,
/// when it answers by `answer_by` at the latest: until the window closes
/// where that comes in time, else until `answer_by`, as also where the
/// window closed without a grant, which no wait would change.
pub(super) fn waiting(closing: Instant, answer_by: Instant, now: Instant) -> Waiting {
    match now < closing && closing <= answer_by {
        true => Waiting::Arbitrate(closing),
        false => Waiting::Pending(answer_by),
    }
}

#[cfg(test)]
mod tests;
