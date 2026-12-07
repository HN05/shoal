use super::*;

/// Queued removals as their records keep them, one the forge started on.
pub(super) fn removals() -> Vec<Removal> {
    let removal = |blocker: &str, started| Removal {
        issue: "https://github.com/team/app/issues/42".to_owned(),
        blocker: format!("https://github.com/team/app/issues/{blocker}"),
        started,
    };
    vec![removal("12", false), removal("13", true)]
}
