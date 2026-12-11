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
    pub number: String,
    pub title: String,
    pub state: PrState,
    pub checks: Checks,
    pub conflict: Option<String>,
    pub errors: Vec<String>,
    pub open: Action,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Checks {
    pub passed: usize,
    pub failed: usize,
    pub other: usize,
    pub pending: usize,
    pub failures: Vec<String>,
    pub summary: Option<String>,
}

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
