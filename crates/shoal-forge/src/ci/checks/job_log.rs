use crate::transport::response::Text;

pub(crate) const MAX_LOG_BYTES: usize = 8 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct JobLog {
    pub text: String,
    pub start_left_out: bool,
}

impl JobLog {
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
