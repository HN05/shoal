use crate::{
    executions::ServiceLimit,
    model::{BusyCache, CacheHolder, HeldBy, MissingReading},
    time::UnixTime,
};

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
        HeldBy::Unestimated => {
            "a waiting build ranked above it, since it has no estimate yet".into()
        }
        HeldBy::BehindUnestimated => "a build without an estimate ranked above it".into(),
        HeldBy::Disk => "low disk space".into(),
        HeldBy::DiskRecovery => "free disk space below the cleanup threshold".into(),
        HeldBy::ItemsClaimed => "changes to linked items".into(),
        HeldBy::NoWaitingWrapper => "no wrapper waiting to restore the agent".into(),
        HeldBy::MaxHeavyAgents => "machine.max_heavy_agents".into(),
        HeldBy::MaxJobs => "machine.max_jobs".into(),
        HeldBy::RepositoryLimit => "agents.max_heavy_running".into(),
        HeldBy::Permits => "runner.permit pool".into(),
        HeldBy::Reading { reading } => format!("no reading of {}", reading_label(reading)),
        HeldBy::Pressure => "critical memory pressure".into(),
        HeldBy::Cpu { busy, level } => format!("CPU: {busy}% busy, {level}% level"),
        HeldBy::Moving => "its space is moving".into(),
        HeldBy::Hub => "the hub is out of reach".into(),
        HeldBy::RestoringPlace => "the terminal restoring the place it ran in".into(),
        HeldBy::Warming { ref caches, until } => {
            let until = until.map(|at| format!(", until {} at most", at.local_minutes()));
            format!(
                "the warming of {}{}",
                caches.join(", "),
                until.unwrap_or_default()
            )
        }
        HeldBy::CachesBusy { ref caches } => {
            let caches: Vec<String> = caches.iter().map(busy_cache_label).collect();
            caches.join(" and ")
        }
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

fn busy_cache_label(BusyCache { cache, holder }: &BusyCache) -> String {
    match holder {
        CacheHolder::Space {
            number: Some(number),
        } => format!(
            "cache {cache}, which {} uses",
            shoal_selectors::Selector::Space(*number)
        ),
        CacheHolder::Space { number: None } => {
            format!("cache {cache}, which work of a removed space uses")
        }
        CacheHolder::Warming { cache: warming } => {
            format!("cache {cache}, which the warming of {warming} uses")
        }
        CacheHolder::WorkAhead => format!("cache {cache}, which work ranked above it takes first"),
    }
}

pub fn reading_label(reading: MissingReading) -> &'static str {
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

#[cfg(test)]
mod tests;
