use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::ci::{JobState, job_failure::JobFailure};

pub const TAIL_BYTES: usize = 8192;

const LINE_BYTES: usize = 1024;

pub const JOB_URL_BYTES: usize = 512;

/// The latest check of one name on a commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitCheck {
    pub name: String,
    pub state: JobState,
    /// The check's link, such as its job's page.
    pub target: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CheckLog {
    pub url: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub job_url: Option<String>,
    pub text: String,
    pub truncated: bool,
    #[serde(default)]
    pub failure: JobFailure,
}

impl CheckLog {
    pub fn from_text(url: &str, name: &str, text: &str, failure: JobFailure) -> Self {
        Self::whole(url, name, text.into(), failure).tail()
    }

    pub fn whole(url: &str, name: &str, text: String, failure: JobFailure) -> Self {
        Self {
            url: url.into(),
            name: name.into(),
            job_url: None,
            text,
            truncated: false,
            failure,
        }
    }

    pub fn tail(mut self) -> Self {
        let mut lines = Vec::new();
        let mut size = 0;
        for line in self.text.split_inclusive('\n').rev() {
            let line = shoal_text::cut_middle(line, LINE_BYTES);
            if size + line.len() > TAIL_BYTES {
                break;
            }
            size += line.len();
            lines.push(line);
        }
        lines.reverse();
        let tail = lines.concat();
        self.truncated |= tail.len() < self.text.len();
        self.text = tail;
        self
    }

    pub fn lacking_start(mut self, start_left_out: bool) -> Self {
        self.truncated |= start_left_out;
        self
    }

    pub fn with_job(self, job_url: String) -> Self {
        Self {
            job_url: Some(job_url).filter(|url| url.len() <= JOB_URL_BYTES),
            ..self
        }
    }
}

#[cfg(test)]
mod tests;
