use anyhow::{Result, ensure};
use shoal_protocol::threads::{Thread, ThreadNumber};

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
    /// A new opener may have moved the thread the caller holds, and another
    /// thread may have taken its number.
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
