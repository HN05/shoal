use shoal_protocol::{
    model::{
        CountedAt, EntryWait, HeldBy, HoldCause, NativePressure, PredictedEnd, QueueEntry, Queues,
        Reservation,
    },
    queue::holds::{held_by_label, reading_label, size_label},
    runs::{Estimate, EstimateSource, ExpectedDuration},
    state::QueueState,
};

pub fn blocked_by(entry: &QueueEntry) -> String {
    match entry.blockers.as_slice() {
        [] => String::new(),
        blockers => format!(", blocked by {}", blockers.join(" and ")),
    }
}

/// What a waiting entry waits for besides its blockers, which
/// [`blocked_by`] names, such as `held by low disk space`. Where its
/// machine's `hold_shown` above it, a hold of the whole machine says only
/// `held`.
pub fn wait_label(wait: &EntryWait, hold_shown: bool) -> Option<String> {
    match wait {
        EntryWait::Next => Some("next".into()),
        EntryWait::Held {
            machine: Some(_), ..
        } if hold_shown => Some("held".into()),
        EntryWait::Held { held_by, .. } => Some(format!("held by {}", held_by_label(held_by))),
        EntryWait::WaitsForUpdate => Some("waits for an update".into()),
        EntryWait::Blocked => None,
    }
}

/// The line that names the hold of every heavy start on a machine once,
/// above the `entries` it holds, such as `admission held: memory 95% in use
/// (opens below 80%, stops work at 98%), 18 entries waiting`.
pub fn machine_hold_label(cause: &HoldCause, entries: usize) -> String {
    let entries = match entries {
        1 => "1 entry".to_owned(),
        entries => format!("{entries} entries"),
    };
    format!(
        "admission held: {}, {entries} waiting",
        hold_cause_label(cause)
    )
}

fn hold_cause_label(cause: &HoldCause) -> String {
    match cause {
        HoldCause::Memory {
            used_percent,
            stall_percent,
            full_stall_percent,
            opens,
            stop,
        } => {
            let some = stall_label(
                "tasks stalled",
                "minute",
                *stall_percent,
                opens.stall_percent,
            );
            let full = stall_label(
                "every task stalled",
                "10 seconds",
                *full_stall_percent,
                opens.full_stall_percent,
            );
            format!(
                "memory {used_percent}% in use (opens below {}%, stops work at {}%){some}{full}",
                opens.used_percent, stop.used_percent
            )
        }
        HoldCause::NativeMemory { pressure } => {
            format!(
                "macOS memory pressure {} (opens at normal)",
                native_label(*pressure)
            )
        }
        HoldCause::Disk { path, free, opens } => format!(
            "{} disk free at {} (opens at {})",
            size_label(*free),
            path.display(),
            size_label(*opens)
        ),
        HoldCause::Reading { reading } => format!("no reading of {}", reading_label(*reading)),
    }
}

fn native_label(pressure: NativePressure) -> &'static str {
    match pressure {
        NativePressure::Warning => "warning",
        NativePressure::Critical => "critical",
    }
}

/// A stall `reading` over the last `window` where it holds admission, at
/// or past the `level` admission opens below.
fn stall_label(what: &str, window: &str, reading: Option<u8>, level: u8) -> String {
    reading
        .filter(|stall| *stall >= level)
        .map(|stall| format!(", {what} {stall}% of the last {window} (opens below {level}%)"))
        .unwrap_or_default()
}

pub fn queued_in(name: Option<&str>, entry: &QueueEntry) -> String {
    let place = name.map(|name| format!(" in {name}")).unwrap_or_default();
    match entry.state {
        QueueState::Queued => format!(
            "Queued {}{place} at position {}{}",
            entry.agent,
            entry.position.unwrap_or(1),
            blocked_by(entry)
        ),
        _ => format!("Starting {}{place}", entry.agent),
    }
}

pub fn command_held_label(held: &HeldBy, estimate: Option<&Estimate>) -> String {
    let label = held_by_label(held);
    match (held, estimate) {
        (HeldBy::Memory { .. } | HeldBy::Booked { .. }, Some(estimate)) => {
            format!("{label}; estimate {}", estimate_label(estimate))
        }
        _ => label,
    }
}

/// When a running build is predicted to end, as a booking counts it.
pub fn running_end_label(end: Option<PredictedEnd>) -> String {
    match end {
        Some(PredictedEnd::By { at }) => format!("ends by {}", at.local_minutes()),
        Some(PredictedEnd::Paused) => "paused".to_owned(),
        None => "no predicted end".to_owned(),
    }
}

/// What a running build holds and reserves, and what that reservation
/// counts it at, as in `holds 2.1 GiB, reserves 1.0 GiB more, counted at
/// its prediction from 3 earlier runs`.
pub fn reservation_label(reservation: &Reservation) -> String {
    let at = match reservation.counted_at {
        CountedAt::Prediction { runs: 1 } => "its prediction from 1 earlier run".to_owned(),
        CountedAt::Prediction { runs } => format!("its prediction from {runs} earlier runs"),
        CountedAt::Estimate => "its whole estimate".to_owned(),
        CountedAt::Jobs { jobs: 1 } => "its 1 job".to_owned(),
        CountedAt::Jobs { jobs } => format!("its {jobs} jobs"),
        CountedAt::AgentStart => "an agent's start, having no estimate".to_owned(),
    };
    format!(
        "holds {}, reserves {} more, counted at {at}",
        size_label(reservation.holds.0),
        size_label(reservation.reserves.0)
    )
}

pub fn estimate_label(estimate: &Estimate) -> String {
    let central = format!(
        "{} from {}",
        size_label(estimate.central()),
        estimate_source_label(estimate.source)
    );
    let memory = match estimate.margin {
        Some(margin) => format!(
            "{}: {central}, {} margin from {}",
            size_label(estimate.memory),
            size_label(margin.memory),
            errors_source_label(margin.errors)
        ),
        None => central,
    };
    match estimate.duration {
        Some(duration) => format!("{memory}; {}", expected_duration_label(&duration)),
        None => memory,
    }
}

fn expected_duration_label(duration: &ExpectedDuration) -> String {
    let seconds = duration.seconds;
    format!(
        "{}: {} from {}, {} margin from {}",
        seconds_label(seconds),
        seconds_label(seconds.saturating_sub(duration.margin)),
        estimate_source_label(duration.source),
        seconds_label(duration.margin),
        errors_source_label(duration.errors)
    )
}

fn seconds_label(seconds: u64) -> String {
    match seconds {
        ..60 => format!("{seconds}s"),
        _ => format!("{}m {}s", seconds / 60, seconds % 60),
    }
}

fn estimate_source_label(source: EstimateSource) -> &'static str {
    match source {
        EstimateSource::Own => "its own runs",
        EstimateSource::Family => "its family's runs",
        EstimateSource::Repository => "the repository's commands",
    }
}

fn errors_source_label(source: EstimateSource) -> &'static str {
    match source {
        EstimateSource::Own => "its own errors",
        EstimateSource::Family => "its family's errors",
        EstimateSource::Repository => "the repository's errors",
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
pub struct Granted {
    pub space: shoal_ids::space_ids::SpaceId,
    pub number: shoal_ids::space_ids::SpaceNumber,
    pub name: shoal_protocol::space_names::SpaceName,
    pub machine: String,
}

crate::output::one_of! {
    #[expect(clippy::large_enum_variant, reason = "a command prints one of them once")]
    pub enum Queue {
        Machines(crate::output::Listing<Queues>),
        Entry(QueueEntry),
        Pooled(shoal_protocol::model::PooledEntry),
        Granted(Granted),
    }
}

crate::output::one_of! {
    #[expect(clippy::large_enum_variant, reason = "a command prints one of them once")]
    pub enum Started {
        Entry(QueueEntry),
        Granted(Granted),
    }
}

crate::output::one_of! {
    #[expect(clippy::large_enum_variant, reason = "a command prints one of them once")]
    pub enum Cancelled {
        Entry(QueueEntry),
        Pooled(shoal_protocol::model::PooledEntry),
    }
}

pub mod memory;

#[cfg(test)]
mod tests;
