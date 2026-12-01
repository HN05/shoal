//! `shoal daemon slow`: the daemon's slow record.
use anyhow::Result;
use shoal_protocol::{hub::MachineSelector, slow_units::SlowUnit};

use crate::{
    cli::{args::service::DaemonSlowArgs, context::CommandContext, leaf::LeafCommand},
    client::slow_units as client,
    time::UnixTime,
};

impl LeafCommand for DaemonSlowArgs {
    const PATH: &'static [&'static str] = &["daemon", "slow"];
    type Output = Vec<SlowUnit>;
}

pub(super) async fn run(ctx: &CommandContext<DaemonSlowArgs>, args: DaemonSlowArgs) -> Result<i32> {
    let since = (args.since).map(|span| UnixTime::now() - span.duration());
    let machine = args.machine.and_then(MachineSelector::named);
    let units = client::slow_units(&ctx.paths, since, machine).await?;
    ctx.show(units, |units| {
        if units.is_empty() {
            outln!("No slow units of work");
        }
        for unit in units {
            for row in rows(unit, &unit.ended.local_seconds()) {
                outln!("{row}");
            }
        }
    })?;
    Ok(0)
}

/// The rows of `unit`, which ended at `ended`: what it was and how long it
/// took, its time per kind, then its slowest steps.
fn rows(unit: &SlowUnit, ended: &str) -> Vec<String> {
    let mut heading = format!(
        "{ended} {} {} {:.1}ms",
        unit.kind, unit.subject, unit.total_ms
    );
    if let Some(space) = &unit.space {
        heading += &format!(" space {space}");
    }
    let kinds: Vec<String> = (unit.kinds.iter())
        .map(|time| format!("{} {:.1}ms", time.kind, time.ms))
        .collect();
    let mut rows = vec![heading];
    if !kinds.is_empty() {
        rows.push(format!("  {}", kinds.join(", ")));
    }
    rows.extend(
        (unit.steps.iter())
            .map(|step| format!("  - {} {} {:.1}ms", step.kind, step.source, step.ms)),
    );
    rows
}

#[cfg(test)]
mod tests;
