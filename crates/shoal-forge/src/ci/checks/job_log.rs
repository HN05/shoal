use crate::transport::response::Text;

/// The most of a job log's end Shoal downloads, in bytes.
pub(crate) const MAX_LOG_BYTES: usize = 8 * 1024 * 1024;

/// A job's log as plain text, which lacks its start when the forge serves
/// more than [`MAX_LOG_BYTES`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct JobLog {
    pub text: String,
    pub start_left_out: bool,
}

impl JobLog {
    /// The log the forge served as `served`, made plain by `plain`. A log
    /// that lacks its start begins at its first line that starts within
    /// what was read.
    pub(crate) fn served(served: &Text, plain: impl FnOnce(&str) -> String) -> Self {
        let start_left_out = served.omitted > 0;
        let lines = match start_left_out {
            true => (served.body.split_once('\n')).map_or("", |(_, rest)| rest),
            false => &served.body,
        };
        Self {
            text: plain(lines),
            start_left_out,
        }
    }
}

#[cfg(test)]
mod tests;
