use shoal_protocol::{
    events::{
        CommandRanEvent, EventDetails, FileEventKind, ShoalEventDetails, ShoalEventKind, SpaceEvent,
    },
    log::LogEntry,
    runs::RunEnd,
};

use crate::cli::turns;

pub(super) const LABEL_WIDTH: usize = "Approval requested".len();

pub(super) fn describe(entry: &LogEntry) -> (String, String) {
    match entry {
        LogEntry::Event(event) => event_line(&event.details),
        LogEntry::File(event) => {
            let label = match event.details.kind {
                FileEventKind::Added => "File added",
                FileEventKind::Removed => "File removed",
            };
            (label.to_owned(), event.details.file.name.clone())
        }
        LogEntry::Shoal(event) => shoal_line(&event.details),
        LogEntry::Turn(entry) => ("First turn".to_owned(), turns::line(&entry.turn)),
    }
}

pub(super) fn space(entry: &LogEntry) -> String {
    match entry {
        LogEntry::Event(event) => event.details.name.to_string(),
        LogEntry::File(event) => event.details.file.space.name.to_string(),
        LogEntry::Shoal(_) => "Shoal".to_owned(),
        LogEntry::Turn(entry) => entry.name.to_string(),
    }
}

fn shoal_line(event: &ShoalEventDetails) -> (String, String) {
    let error = event.error.clone();
    let (label, details) = match event.kind {
        ShoalEventKind::DaemonStarted => ("Daemon started", event.version.clone()),
        ShoalEventKind::DaemonStopped => ("Daemon stopped", error),
        ShoalEventKind::DaemonRestarted => ("Daemon restarted", None),
        ShoalEventKind::ConfigReloaded if error.is_some() => ("Config rejected", error),
        ShoalEventKind::ConfigReloaded => ("Config reloaded", None),
        ShoalEventKind::CleanupRan if event.removed.is_empty() => ("Cleanup failed", error),
        ShoalEventKind::CleanupRan => ("Cleanup removed", Some(removed(event, error))),
        ShoalEventKind::MachineNews => {
            let news = event.news.as_ref();
            ("Machine news", news.map(|news| news.message.clone()))
        }
    };
    (label.to_owned(), details.unwrap_or_default())
}

fn removed(event: &ShoalEventDetails, error: Option<String>) -> String {
    let names: Vec<_> = event.removed.iter().map(ToString::to_string).collect();
    let names = names.join(", ");
    match error {
        Some(error) => format!("{names}; failed: {error}"),
        None => names,
    }
}

fn event_line(details: &EventDetails) -> (String, String) {
    match &details.event {
        SpaceEvent::CommandRan { command: ran } => ("Command ran".to_owned(), command(ran)),
        _ => shoal_protocol::events::text::line(details),
    }
}

fn command(ran: &CommandRanEvent) -> String {
    let took = std::time::Duration::from_millis(ran.duration_ms);
    let mut text = format!(
        "{}: peak {} in {}",
        ran.command,
        crate::cli::ui::size_label(ran.peak.0),
        crate::cli::ui::duration_label(took)
    );
    if ran.oom_killed {
        text += ", the OOM killer killed a process of it";
    } else if let Some(stop) = &ran.stop {
        text += &format!(", stopped: {stop}");
    } else if ran.end == RunEnd::Stopped {
        text += ", stopped";
    }
    if let Some(estimate) = &ran.estimate {
        text += &format!(", estimate {}", crate::cli::ui::estimate_label(estimate));
    }
    if let Some(predicted) = &ran.predicted {
        let runs = match predicted.from {
            1 => "1 earlier run".to_owned(),
            from => format!("{from} earlier runs"),
        };
        text += &format!(
            ", counted down to {} as predicted from {runs}",
            crate::cli::ui::size_label(predicted.least.0)
        );
    }
    text
}

#[cfg(test)]
mod tests;
