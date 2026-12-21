use std::time::Duration;

use shoal_protocol::{
    model::{MemoryAccount, UseStep},
    queue::holds::size_label,
    time::UnixTime,
};

/// The windows over which [`use_lines`] sums up a machine's use, each with
/// its name.
const WINDOWS: [(Duration, &str); 3] = [
    (Duration::from_secs(60 * 60), "the last hour"),
    (Duration::from_secs(6 * 60 * 60), "6 hours"),
    (Duration::from_secs(24 * 60 * 60), "the day"),
];

/// How admission counted a machine's memory, a line per step from the RAM
/// below its warning threshold to what it leaves for new work, leaving out
/// steps of nothing.
pub fn memory_account_lines(account: &MemoryAccount) -> Vec<String> {
    let in_use = account.total.0.saturating_sub(account.available.0);
    let mut lines = vec![
        format!(
            "{} of {} RAM available, {} in use",
            size_label(account.available.0),
            size_label(account.total.0),
            size_label(in_use)
        ),
        format!(
            "  {} below the {}% warning, less the {} in use",
            size_label(account.below_warning.0),
            account.warning_percent,
            size_label(in_use)
        ),
    ];
    let mut step = |sign: char, bytes: u64, what: String| {
        if bytes > 0 {
            lines.push(format!("{sign} {} {what}", size_label(bytes)));
        }
    };
    step(
        '+',
        account.swap_covered.0,
        "of the running builds' margins that swap holds".into(),
    );
    let outside = (account.outside)
        .map(|outside| format!(", now {},", size_label(outside.0)))
        .unwrap_or_default();
    step(
        '-',
        account.outside_margin.0,
        format!("kept for memory outside Shoal{outside} to grow"),
    );
    let bookings = account.bookings;
    let unused = match account.limit_unused {
        Some(_) => "unused under the memory limit on Shoal's work",
        None => "unused",
    };
    lines.push(format!("= {} {unused}", size_label(account.unused.0)));
    let mut step = |bytes: u64, what: String| {
        if bytes > 0 {
            lines.push(format!("- {} {what}", size_label(bytes)));
        }
    };
    step(
        bookings.starting(),
        format!(
            "booked by {}, {} each",
            agents_label(bookings.starting_agents),
            size_label(bookings.agent_start.0)
        ),
    );
    step(
        bookings.jobs.0,
        "that running CI jobs have yet to use".into(),
    );
    step(
        bookings.builds.0,
        "that running commands and seed builds have yet to use".into(),
    );
    step(
        bookings.margins.0,
        "for their margins, pooled, which they use last".into(),
    );
    let short = match account.short.0 {
        0 => String::new(),
        short => format!(", bookings pass it by {}", size_label(short)),
    };
    lines.push(format!(
        "= {} left for new work{short}",
        size_label(account.left.0)
    ));
    lines
}

/// How busy a machine's CPU was and how much of its RAM was in use over
/// the windows its `used` steps reach back to at `now`, such as `CPU busy
/// 85% over the last hour, 60% over 6 hours`. A window that holds no step
/// more than the window before it goes unnamed.
pub fn use_lines(used: &[UseStep], now: UnixTime) -> Vec<String> {
    let Some(oldest) = used.iter().map(|step| step.at).min() else {
        return Vec::new();
    };
    let windows: Vec<(Vec<&UseStep>, &str)> = (WINDOWS.iter().enumerate())
        .filter(|(index, _)| {
            let narrower = index.checked_sub(1).map(|narrower| WINDOWS[narrower].0);
            narrower.is_none_or(|narrower| oldest < now - narrower)
        })
        .map(|(_, (window, name))| {
            let steps = used.iter().filter(|step| step.at >= now - *window);
            (steps.collect(), *name)
        })
        .collect();
    let mut lines = Vec::new();
    let cpu = shares(&windows, |step| step.cpu_busy_percent);
    if !cpu.is_empty() {
        lines.push(format!("CPU busy {}", cpu.join(", ")));
    }
    let memory = shares(&windows, |step| step.memory_used_percent);
    if !memory.is_empty() {
        let peak = (used.iter().filter_map(|step| step.memory_peak_percent)).max();
        let peak = peak.map(|peak| format!(", at most {peak}%"));
        lines.push(format!(
            "RAM in use {}{}",
            memory.join(", "),
            peak.unwrap_or_default()
        ));
    }
    lines
}

/// The mean of `share` over each window's steps that read it, as `85% over
/// the last hour`.
fn shares(
    windows: &[(Vec<&UseStep>, &str)],
    share: impl Fn(&UseStep) -> Option<u8>,
) -> Vec<String> {
    (windows.iter())
        .filter_map(|(steps, name)| {
            let read: Vec<u32> = (steps.iter())
                .filter_map(|step| share(step))
                .map(u32::from)
                .collect();
            let count = u32::try_from(read.len()).ok().filter(|count| *count > 0)?;
            let mean = (read.iter().sum::<u32>() + count / 2) / count;
            Some(format!("{mean}% over {name}"))
        })
        .collect()
}

fn agents_label(count: u32) -> String {
    match count {
        1 => "1 starting agent".to_owned(),
        count => format!("{count} starting agents"),
    }
}

#[cfg(test)]
mod tests;
