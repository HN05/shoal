//! The PR tab: the PRs a space links, with their CI checks.
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    forge::items::link::LinkKind,
    subscriptions::records::{Check, Link},
};

use super::super::{
    Action,
    sidebar::{PrState, pr_state},
};
use crate::{Model, Msg};

#[derive(Debug, Clone)]
pub struct PrCard {
    /// Such as `#12`.
    pub number: String,
    /// The title, or the URL before the daemon has read it.
    pub title: String,
    pub state: PrState,
    pub checks: Checks,
    /// Such as `Conflicts with its base`; none when it merges cleanly or
    /// the forge has not checked.
    pub conflict: Option<String>,
    /// What the daemon could not read of it.
    pub errors: Vec<String>,
    pub open: Action,
}

/// A PR's checks on its head, counted by outcome.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Checks {
    pub passed: usize,
    pub failed: usize,
    /// Those that finished without passing or failing, such as cancelled
    /// ones.
    pub other: usize,
    pub pending: usize,
    /// The failed checks' names.
    pub failures: Vec<String>,
    /// Such as `2 passed, 1 failed`; none without checks.
    pub summary: Option<String>,
}

/// The PRs `space` links, newest first.
pub(crate) fn prs(model: &Model, space: &SpaceId) -> Vec<PrCard> {
    let mut prs: Vec<_> = (model.replica.links_of(space))
        .filter(|link| link.kind == LinkKind::Pr)
        .collect();
    prs.sort_by_key(|link| std::cmp::Reverse(link.url.number().get()));
    prs.into_iter().map(card).collect()
}

fn card(link: &Link) -> PrCard {
    let url = link.url.url().to_owned();
    PrCard {
        number: format!("#{}", link.url.number().get()),
        title: link.title.clone().unwrap_or_else(|| url.clone()),
        state: pr_state(link.state),
        checks: checks(&link.checks),
        conflict: (link.conflict == Some(true)).then(|| "Conflicts with its base".to_owned()),
        errors: (link.lookup_errors.iter())
            .map(|error| format!("{}: {}", error.source, error.message))
            .collect(),
        open: Action::new("Open", Msg::OpenUrl(url)),
    }
}

pub(crate) fn checks(checks: &[Check]) -> Checks {
    let mut counted = Checks::default();
    for check in checks {
        if !check.complete {
            counted.pending += 1;
        } else if check.state.passed() {
            counted.passed += 1;
        } else if check.state.failed() {
            counted.failed += 1;
            counted.failures.push(check.name.clone());
        } else {
            counted.other += 1;
        }
    }
    let parts: Vec<String> = [
        (counted.passed, "passed"),
        (counted.failed, "failed"),
        (counted.other, "ended otherwise"),
        (counted.pending, "pending"),
    ]
    .into_iter()
    .filter(|(count, _)| *count > 0)
    .map(|(count, outcome)| format!("{count} {outcome}"))
    .collect();
    counted.summary = (!parts.is_empty()).then(|| parts.join(", "));
    counted
}
