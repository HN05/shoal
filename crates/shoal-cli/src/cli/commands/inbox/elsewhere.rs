use std::collections::HashSet;

use shoal_protocol::{
    hub::directory::{HubView, Listed},
    list_status::ListStatus,
    model::HiddenSpaces,
    threads::Thread,
};

use crate::{
    cli::{list_status::ListStatusStyle, output::Style, ui::Cell},
    client::output::inbox::{Item, Need},
};

const NEEDS_USER: [ListStatus; 5] = [
    ListStatus::NeedsInput,
    ListStatus::Blocked,
    ListStatus::Failed,
    ListStatus::Asleep,
    ListStatus::Ready,
];

pub(super) fn items(view: Option<&HubView>, keeps: impl Fn(&Listed) -> bool) -> Vec<Item> {
    let spaces: Vec<&Listed> = (view.into_iter())
        .flat_map(|view| view.directory.shown_spaces(HiddenSpaces::Left))
        .filter(|remote| keeps(remote))
        .collect();
    // Each item names its need, so it carries its space without the
    // space's other threads and requests.
    let bare: Vec<Listed> = spaces
        .iter()
        .map(|remote| remote.without_requests())
        .collect();
    let item = |space: &Listed, need| Item::Elsewhere {
        space: space.clone(),
        need,
    };
    let each = || spaces.iter().zip(&bare);
    let copies = each().flat_map(|(remote, bare)| {
        (remote.space.threads.iter())
            .filter(|thread| thread.waits_for_user())
            .map(move |thread| (bare, thread))
    });
    let threads = once_each(copies)
        .into_iter()
        .map(|(bare, thread)| item(bare, Need::Thread(Box::new(thread.clone()))));
    let approvals = each().flat_map(|(remote, bare)| {
        (remote.space.approvals.iter())
            .filter(|request| request.waits_for_user())
            .map(|request| item(bare, Need::Approval(request.clone())))
    });
    let statuses = each()
        .filter(|(remote, _)| NEEDS_USER.contains(&remote.space.status))
        .map(|(remote, bare)| item(bare, Need::Status(remote.space.status)));
    threads.chain(approvals).chain(statuses).collect()
}

/// One copy of each thread among `copies`: a machine reports a thread
/// under each of its spaces that numbers it, so the thread waits once,
/// under the space it was opened in where that space is listed, else under
/// the first listed space that numbers it.
fn once_each<'a, S>(copies: impl Iterator<Item = (S, &'a Thread)>) -> Vec<(S, &'a Thread)> {
    let (canonical, others): (Vec<_>, Vec<_>) =
        copies.partition(|(_, thread)| thread.number == thread.canonical());
    let mut seen = HashSet::new();
    (canonical.into_iter().chain(others))
        .filter(|(_, thread)| seen.insert(thread.canonical()))
        .collect()
}

pub(super) fn kind(need: &Need) -> Cell {
    match need {
        Need::Thread(thread) => (
            format!("thread {}", thread.number.thread()),
            Some(Style::Warning),
        ),
        Need::Approval(request) => (
            format!("approval {}", request.number.approval()),
            Some(Style::Warning),
        ),
        Need::Status(status) => (status.label().into(), Some(status.style())),
    }
}

pub(super) fn text(remote: &Listed, need: &Need) -> String {
    match need {
        Need::Thread(thread) => thread.one_line(),
        Need::Approval(request) => super::super::approvals::about(request),
        Need::Status(_) => (remote.space.progress.as_ref())
            .and_then(|progress| progress.status.clone())
            .unwrap_or_default(),
    }
}
