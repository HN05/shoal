use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_states::states;

pub const LISTED_TESTS: usize = 8;

pub const TEST_NAME_BYTES: usize = 160;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct JobFailure {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ending: Option<JobEnding>,
    #[serde(default, skip_serializing_if = "FailedTests::is_empty")]
    pub failed_tests: FailedTests,
}

states!(
    /// How a failed job's log ends, which tells a failing command from a
    /// runner that stopped during a step.
    JobEnding {
        /// The runner reported the job's end after the failing step.
        Reported => "reported",
        Cancelled => "cancelled",
        /// The log stops without the runner's end of the job.
        CutOff => "cut_off",
    }
);

impl JobEnding {
    /// Why the job failed, where its failing step's output does not say.
    pub fn explanation(self) -> Option<&'static str> {
        match self {
            Self::Reported => None,
            Self::Cancelled => Some(
                "the runner cancelled the job mid-step, as a cancelled run or a stopped machine does",
            ),
            Self::CutOff => Some(
                "the log stops mid-step without the runner's end of the job, as when the runner is killed or disconnected",
            ),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FailedTests {
    pub names: Vec<String>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub unlisted: usize,
}

fn is_zero(count: &usize) -> bool {
    *count == 0
}

impl JobFailure {
    pub fn new(step: Option<String>, ending: Option<JobEnding>, log: &str) -> Self {
        Self {
            step,
            ending,
            failed_tests: FailedTests::in_log(log),
        }
    }

    /// The failed step, why the job ended where its log does not say, and
    /// at most `listed_tests` failed tests, each name cut to `name_bytes`.
    pub fn clauses(&self, listed_tests: usize, name_bytes: usize) -> Vec<String> {
        let cut = |name: &str| shoal_text::cut_bytes(name.to_owned(), name_bytes);
        let step = (self.step.iter()).map(|step| format!("failed step: {}", cut(step)));
        let ending = (self.ending.and_then(JobEnding::explanation)).map(str::to_owned);
        let tests = (!self.failed_tests.is_empty()).then(|| {
            let summary = self.failed_tests.summary(listed_tests, name_bytes);
            format!("failed tests: {summary}")
        });
        step.chain(ending).chain(tests).collect()
    }
}

impl FailedTests {
    /// The tests that a log of cargo-nextest, the Rust test harness, Python's
    /// unittest or pytest names as failed, in the order of their first
    /// failure. A test that passes on a later try is left out.
    pub fn in_log(log: &str) -> Self {
        let mut failed: Vec<&str> = Vec::new();
        for line in log.lines() {
            match test_outcome(line) {
                Some((name, true)) if !failed.contains(&name) => failed.push(name),
                Some((name, false)) => failed.retain(|failed| *failed != name),
                _ => {}
            }
        }
        let unlisted = failed.len().saturating_sub(LISTED_TESTS);
        let names = (failed.into_iter().take(LISTED_TESTS))
            .map(|name| shoal_text::cut_bytes(name.to_owned(), TEST_NAME_BYTES))
            .collect();
        Self { names, unlisted }
    }

    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }

    /// At most `listed` names, each cut to `name_bytes`, then the count of
    /// the rest.
    pub fn summary(&self, listed: usize, name_bytes: usize) -> String {
        let mut parts: Vec<String> = (self.names.iter().take(listed))
            .map(|name| shoal_text::cut_bytes(name.clone(), name_bytes))
            .collect();
        let rest = self.names.len() - parts.len() + self.unlisted;
        if rest > 0 {
            parts.push(format!("{rest} more"));
        }
        parts.join(", ")
    }
}

/// A test's name and whether the line reports it failed.
fn test_outcome(line: &str) -> Option<(&str, bool)> {
    nextest_outcome(line)
        .or_else(|| libtest_outcome(line))
        .or_else(|| unittest_failure(line))
        .or_else(|| pytest_failure(line))
        .filter(|(name, _)| !name.is_empty())
}

/// `FAIL [   0.861s] (3129/3915) crate tests::name`, where a retry starts
/// with `TRY 2`.
fn nextest_outcome(line: &str) -> Option<(&str, bool)> {
    let line = line.trim_start();
    let line = match line.strip_prefix("TRY ") {
        Some(retry) => retry
            .trim_start_matches(|c: char| c.is_ascii_digit())
            .trim_start(),
        None => line,
    };
    let (status, rest) = line.split_once(" [")?;
    let failed = match status.trim_end() {
        "PASS" | "LEAK" => false,
        "FAIL" | "TIMEOUT" | "ABORT" | "LEAK-FAIL" => true,
        status if is_signal(status) => true,
        _ => return None,
    };
    let (_, rest) = rest.split_once("s] ")?;
    let name = match rest.trim_start().strip_prefix('(') {
        Some(counted) => counted.split_once(") ")?.1,
        None => rest,
    };
    Some((name.trim(), failed))
}

/// nextest names a test a signal ended by the signal, such as `SIGSEGV`.
fn is_signal(status: &str) -> bool {
    (status.strip_prefix("SIG"))
        .is_some_and(|name| !name.is_empty() && name.bytes().all(|b| b.is_ascii_uppercase()))
}

/// `test tests::name ... FAILED`
fn libtest_outcome(line: &str) -> Option<(&str, bool)> {
    let (name, result) = line.strip_prefix("test ")?.rsplit_once(" ... ")?;
    match result.trim_end() {
        "FAILED" => Some((name, true)),
        "ok" => Some((name, false)),
        _ => None,
    }
}

/// `FAIL: test_name (module.Class.test_name)` or `ERROR: ...`, where a
/// failed subtest follows with its message or parameters.
fn unittest_failure(line: &str) -> Option<(&str, bool)> {
    let name = (line.strip_prefix("FAIL: ")).or_else(|| line.strip_prefix("ERROR: "))?;
    let name = name.trim_end();
    let (test, rest) = name.split_once(" (")?;
    let (case, _) = rest.split_once(')')?;
    let one_word = |text: &str| !text.is_empty() && !text.contains(' ');
    (one_word(test) && one_word(case) && case.contains('.')).then_some((name, true))
}

/// `FAILED tests/test_x.py::test_name - AssertionError`
fn pytest_failure(line: &str) -> Option<(&str, bool)> {
    let rest = line.strip_prefix("FAILED ")?;
    let name = rest.split_once(" - ").map_or(rest, |(name, _)| name);
    name.contains("::").then_some((name.trim_end(), true))
}

#[cfg(test)]
mod tests;
