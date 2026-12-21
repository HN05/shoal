use shoal_protocol::{model::MemoryAccount, queue::holds::size_label};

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

fn agents_label(count: u32) -> String {
    match count {
        1 => "1 starting agent".to_owned(),
        count => format!("{count} starting agents"),
    }
}

#[cfg(test)]
mod tests;
