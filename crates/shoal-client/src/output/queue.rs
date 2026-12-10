use shoal_protocol::{
    executions::ServiceLimit,
    model::{HeldBy, QueueEntry, Queues},
    runs::{Estimate, EstimateSource},
    state::QueueState,
};

pub fn blocked_by(entry: &QueueEntry) -> String {
    match entry.blockers.as_slice() {
        [] => String::new(),
        blockers => format!(", blocked by {}", blockers.join(" and ")),
    }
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
        HeldBy::Memory { needed, left } => format!(
            "memory: needs {}, {} left",
            size_label(needed),
            size_label(left)
        ),
        HeldBy::Unestimated => {
            "a waiting build ranked above it, since it has no estimate yet".into()
        }
        HeldBy::BehindUnestimated => "a build without an estimate ranked above it".into(),
        HeldBy::Disk => "low disk space".into(),
        HeldBy::MaxHeavyAgents => "machine.max_heavy_agents".into(),
        HeldBy::MaxJobs => "machine.max_jobs".into(),
        HeldBy::RepositoryLimit => "agent.max_heavy_running".into(),
        HeldBy::Permits => "runner.permit pool".into(),
        HeldBy::Reading => "critical or missing reading".into(),
        HeldBy::Cpu { busy, level } => format!("CPU: {busy}% busy, {level}% level"),
        HeldBy::Moving => "its space is moving".into(),
        HeldBy::Hub => "the hub is out of reach".into(),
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

pub fn command_held_label(held: &HeldBy, estimate: Option<&Estimate>) -> String {
    let label = held_by_label(held);
    match (held, estimate) {
        (HeldBy::Memory { .. }, Some(estimate)) => {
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
    match estimate.margin {
        Some(margin) => format!(
            "{}: {central}, {} margin from {}",
            size_label(estimate.memory),
            size_label(margin.memory),
            errors_source_label(margin.errors)
        ),
        None => central,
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
