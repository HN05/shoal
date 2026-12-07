use super::*;

/// Attempts as their records keep them.
pub(super) fn attempts() -> Vec<Attempt> {
    vec![Attempt {
        issue: "https://github.com/team/app/issues/42".to_owned(),
        blocker: "https://github.com/team/app/issues/12".to_owned(),
    }]
}
