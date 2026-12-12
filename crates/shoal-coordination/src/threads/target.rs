use anyhow::{Result, ensure};
use shoal_protocol::threads::{Thread, ThreadNumber};

/// The thread a post or a resolution is for: the number that names it, and
/// the key a caller that holds the thread already expects it to have.
#[derive(Debug, Clone, Copy)]
pub struct ThreadTarget {
    pub number: ThreadNumber,
    pub expected: Option<i64>,
}

impl From<ThreadNumber> for ThreadTarget {
    fn from(number: ThreadNumber) -> Self {
        Self {
            number,
            expected: None,
        }
    }
}

impl ThreadTarget {
    /// Refuse `thread`, which the number names, where its key is not the
    /// one expected: a new opener moved the thread the caller holds, and
    /// another took its number.
    pub(super) fn check(&self, thread: &Thread) -> Result<()> {
        if let Some(expected) = self.expected {
            ensure!(
                thread.id == expected,
                "thread {} is no longer the thread you hold; a new opener moved it",
                thread.number.thread()
            );
        }
        Ok(())
    }
}
