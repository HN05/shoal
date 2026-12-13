use shoal_protocol::{
    executions::ServiceLimit,
    model::{EntryWait, HeldBy, HoldCause, MissingReading, NativePressure, QueueEntry, Queues},
    runs::{Estimate, EstimateSource, ExpectedDuration},
    state::QueueState,
    time::UnixTime,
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

pub fn held_by_label(held: &HeldBy) -> String {
    match *held {
        HeldBy::Memory {
            needed,
            left,
            whole_machine,
        } => format!(
            "memory: needs {}, {} left",
            needed_label(needed, whole_machine),
            size_label(left)
        ),
        HeldBy::Booked {
            needed,
            left,
            at,
            whole_machine,
        } => format!(
            "memory: needs {}, {} left; {}",
            needed_label(needed, whole_machine),
            size_label(left),
            match at {
                Some(at) => format!("booked for {}", at.local_minutes()),
                None => "booked once a build of unknown length ends".into(),
            }
        ),
        HeldBy::BehindBooking { booked, ends } => behind_booking_label(booked, ends),
        HeldBy::BehindBuild => "a build waiting for memory ranked above it".into(),
        HeldBy::Unestimated => {
            "a waiting build ranked above it, since it has no estimate yet".into()
        }
        HeldBy::BehindUnestimated => "a build without an estimate ranked above it".into(),
        HeldBy::Disk => "low disk space".into(),
        HeldBy::MaxHeavyAgents => "machine.max_heavy_agents".into(),
        HeldBy::MaxJobs => "machine.max_jobs".into(),
        HeldBy::RepositoryLimit => "agents.max_heavy_running".into(),
        HeldBy::Permits => "runner.permit pool".into(),
        HeldBy::Reading { reading } => format!("no reading of {}", reading_label(reading)),
        HeldBy::Pressure => "critical memory pressure".into(),
        HeldBy::Cpu { busy, level } => format!("CPU: {busy}% busy, {level}% level"),
        HeldBy::Moving => "its space is moving".into(),
        HeldBy::Hub => "the hub is out of reach".into(),
        HeldBy::Recovery => "healthy readings after its stop".into(),
        HeldBy::OomBackoff { kills, until } => format!(
            "a backoff after {kills} OOM kills, until {}",
            until.local_minutes()
        ),
        HeldBy::UpstreamLimit {
            limit,
            until,
            ref model,
            ref upstream,
            ref reported_by,
            next_probe,
        } => {
            let limit = match limit {
                ServiceLimit::RateLimited => "rate limited",
                ServiceLimit::Exhausted => "out of quota",
            };
            let model = model.as_ref().map(|model| format!(" on {model}"));
            let upstream = upstream.as_ref().map(|upstream| format!(" at {upstream}"));
            let by = (reported_by.as_ref()).map(|machine| format!(", reported by {machine}"));
            let probe = next_probe.map(|at| format!(", next probe at {}", at.local_minutes()));
            format!(
                "upstream {limit}{}{} until {}{}{}",
                model.unwrap_or_default(),
                upstream.unwrap_or_default(),
                until.local_minutes(),
                by.unwrap_or_default(),
                probe.unwrap_or_default()
            )
        }
    }
}

fn reading_label(reading: MissingReading) -> &'static str {
    match reading {
        MissingReading::Memory => "the machine's memory",
        MissingReading::WorkMemory => "the work's memory",
        MissingReading::Cpu => "the CPU",
    }
}

fn behind_booking_label(booked: Option<UnixTime>, ends: Option<UnixTime>) -> String {
    let Some(booked) = booked else {
        return "a build ranked above it, booked once a build of unknown length ends".into();
    };
    let ends = match ends {
        Some(ends) => format!("would end at {}", ends.local_minutes()),
        None => "has no predicted length".into(),
    };
    format!(
        "a build booked for {} ranked above it; this one {ends} and does not fit beside it",
        booked.local_minutes()
    )
}

/// The memory a build needs, which is the whole machine where its estimate
/// passes what the machine's work may use.
fn needed_label(needed: u64, whole_machine: bool) -> String {
    match whole_machine {
        true => format!("{}, the whole machine", size_label(needed)),
        false => size_label(needed),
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

pub fn size_label(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    let bytes = bytes as f64;
    if bytes < KIB {
        format!("{bytes} B")
    } else if bytes < KIB * KIB {
        format!("{:.0} KiB", bytes / KIB)
    } else if bytes < KIB * KIB * KIB {
        format!("{:.0} MiB", bytes / KIB / KIB)
    } else {
        format!("{:.1} GiB", bytes / KIB / KIB / KIB)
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
        Machines(Queues),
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

#[cfg(test)]
mod tests;
