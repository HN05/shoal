//! What a start and the queue's lists say of work waiting in the agent
//! queue, and of the memory it waits for.
use shoal_protocol::{
    executions::ServiceLimit,
    model::{HeldBy, QueueEntry, Queues},
    runs::{Estimate, EstimateSource},
    state::QueueState,
};

/// What still blocks `entry`, after a comma: `, blocked by its setup and
/// the hub's pool`; nothing when nothing does.
pub fn blocked_by(entry: &QueueEntry) -> String {
    match entry.blockers.as_slice() {
        [] => String::new(),
        blockers => format!(", blocked by {}", blockers.join(" and ")),
    }
}

/// What a start says of the agent of `entry`, queued in the space `name`,
/// or without `name` after a line that named the space.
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

/// What holds a waiting entry back: `memory: needs 4.0 GiB, 1.2 GiB left`,
/// `memory kept for api-tests`, a limit's setting, low disk space, a failed
/// reading, `CPU: 97% busy, 95% level`, its space's move or the upstream
/// limit of what it would send: `upstream rate limited on glm-5.3 at
/// https://gateway until 12-09 21:00, next probe at 12-08 15:40`.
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

/// What holds a waiting `shoal run` command back, as [`held_by_label`]
/// says it, followed while it waits for memory by its `estimate`:
/// `memory: needs 4.0 GiB, 1.2 GiB left; estimate 4.0 GiB: 3.2 GiB from its
/// family's runs, 0.8 GiB margin from its own errors`.
pub fn command_held_label(held: &HeldBy, estimate: Option<&Estimate>) -> String {
    let label = held_by_label(held);
    match (held, estimate) {
        (HeldBy::Memory { .. }, Some(estimate)) => {
            format!("{label}; estimate {}", estimate_label(estimate))
        }
        _ => label,
    }
}

/// What a build is expected to use and whose runs say so: `4.0 GiB: 3.2
/// GiB from its own runs, 0.8 GiB margin from its family's errors`, or
/// `3.2 GiB from its own runs` for an estimate recorded without a margin.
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

/// Whose runs a command's estimate read, as `its family's runs`.
fn estimate_source_label(source: EstimateSource) -> &'static str {
    match source {
        EstimateSource::Own => "its own runs",
        EstimateSource::Family => "its family's runs",
        EstimateSource::Repository => "the repository's commands",
    }
}

/// Whose prediction errors set an estimate's margin, as `its family's
/// errors`.
fn errors_source_label(source: EstimateSource) -> &'static str {
    match source {
        EstimateSource::Own => "its own errors",
        EstimateSource::Family => "its family's errors",
        EstimateSource::Repository => "the repository's errors",
    }
}

/// A size in bytes as lists show it: `512 B`, `12 KiB`, `640 MiB` or `1.5 GiB`.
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

/// A pooled start `shoal queue start` had the hub grant a machine, which
/// starts its agent now.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
pub struct Granted {
    pub space: shoal_ids::space_ids::SpaceId,
    pub number: shoal_ids::space_ids::SpaceNumber,
    pub name: shoal_protocol::space_names::SpaceName,
    /// The name of the machine the hub granted it to.
    pub machine: String,
}

crate::output::one_of! {
    /// What `shoal queue` prints: every machine's queued agents, the
    /// entry its picker started or cancelled, or the pooled start its
    /// picker cancelled or started.
    #[expect(clippy::large_enum_variant, reason = "a command prints one of them once")]
    pub enum Queue {
        Machines(Queues),
        Entry(QueueEntry),
        Pooled(shoal_protocol::model::PooledEntry),
        Granted(Granted),
    }
}

crate::output::one_of! {
    /// What `shoal queue start` prints: the entry it started, or the
    /// pooled start the hub granted a machine.
    #[expect(clippy::large_enum_variant, reason = "a command prints one of them once")]
    pub enum Started {
        Entry(QueueEntry),
        Granted(Granted),
    }
}

crate::output::one_of! {
    /// What `shoal queue cancel` prints: the entry it cancelled, or the
    /// space of the start it took out of the hub's pool.
    #[expect(clippy::large_enum_variant, reason = "a command prints one of them once")]
    pub enum Cancelled {
        Entry(QueueEntry),
        Pooled(shoal_protocol::model::PooledEntry),
    }
}

#[cfg(test)]
mod tests;
