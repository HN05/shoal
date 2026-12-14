use super::{Cell, ListStatus, ListStatusStyle, PooledEntry, Style, number_cell};

pub(super) fn pooled_cells(space: &PooledEntry, repository: String) -> [Cell; 7] {
    let (status, subject) = pooled_status(space);
    [
        number_cell(space.number),
        (space.name.to_string(), Some(Style::Heading)),
        (repository, None),
        ("pool".into(), None),
        (String::new(), None),
        (status.into(), Some(ListStatus::Queued.style())),
        (subject, None),
    ]
}

pub(super) fn pooled_repository(space: &PooledEntry) -> &str {
    (space.repository.as_ref()).map_or("unknown repository", |repository| repository.name.as_str())
}

fn pooled_status(space: &PooledEntry) -> (&'static str, String) {
    if space.blockers.is_empty() {
        let task = space
            .task
            .map(|task| task.label().to_owned())
            .unwrap_or_default();
        return ("queued, waits for a machine with room", task);
    }
    let waits = space
        .blockers
        .iter()
        .map(|blocker| format!("{} ({})", blocker.target, blocker.reason))
        .collect::<Vec<_>>();
    ("queued", format!("blocked by {}", waits.join(", ")))
}
