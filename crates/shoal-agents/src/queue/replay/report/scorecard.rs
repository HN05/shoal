//! The few figures of a replay that say whether a policy serves the user:
//! a `full` machine's cores kept busy, CI and other work done soon, and no
//! work lost to stops, the OOM killer or overruns.
use std::{collections::BTreeMap, fmt::Write as _};

use serde::Serialize;
use shoal_protocol::rank::Tier;

use super::{Report, Stats, duration, gib_hours, name};
use crate::queue::waits::{WaitKind, WaitReason};

/// A replay's figures that a policy change should improve, or not worsen.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Scorecard {
    /// The mean share of the cores the work kept busy, none where nothing
    /// ran: idle cores are wasted on a `full` machine.
    pub cpu_busy: Option<f64>,
    /// The share of the cores' time left idle while waiting work could
    /// have used it.
    pub cores_idle_beside_waits: Option<f64>,
    /// The seconds waiting work spent while idle cores had room for it.
    pub waited_beside_idle_cores: u64,
    /// Those seconds by the reason that held the work.
    pub held_beside_idle_cores: BTreeMap<WaitReason, u64>,
    /// The seconds from each CI job's arrival to its end, of the jobs that
    /// ended.
    pub ci_jobs: Option<Stats>,
    pub waits_by_kind: BTreeMap<WaitKind, Stats>,
    /// By the tier the work had before it waited, so starving higher-ranked
    /// work shows.
    pub waits_by_tier: BTreeMap<Tier, Stats>,
    /// The seconds from each kind of work's arrival to its end, work done
    /// again included, of the work that ended, and their mean.
    pub to_end_by_kind: BTreeMap<WaitKind, Stats>,
    pub mean_to_end_by_kind: BTreeMap<WaitKind, u64>,
    pub makespan: Option<u64>,
    pub finished: usize,
    /// The work that never started before the replay ended.
    pub unstarted: usize,
    /// The CI jobs, commands and seed builds that started and did not end
    /// before the replay did.
    pub unended: usize,
    pub too_large: usize,
    pub lost: Lost,
    /// The byte-seconds the running work held past RAM, in swap: the buffer
    /// that let mispredicted work run on, slower, rather than stop.
    pub in_swap: u128,
}

/// The work a replay lost and ran again, or put at risk.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Lost {
    /// Commands higher-ranked work stopped, or whose pause lasted too long.
    pub stops: usize,
    pub protection_stops: usize,
    pub oom_kills: usize,
    pub pauses: usize,
    /// The seconds the stopped and killed runs had run.
    pub seconds: u64,
    /// The stops and kills that heeding the estimates would have avoided.
    pub foreseen: usize,
    /// The runs that held more than admission counted them at.
    pub overruns: usize,
}

impl Scorecard {
    pub fn of(report: &Report) -> Self {
        Self {
            cpu_busy: report.usage.mean.overall.map(|shares| shares.cpu),
            cores_idle_beside_waits: report.cores_idle_beside_waits,
            waited_beside_idle_cores: report.waited_with_room.overall.map_or(0, |room| room.cpu),
            held_beside_idle_cores: report.held_beside_idle_cores.clone(),
            ci_jobs: report.completion.by_kind.get(&WaitKind::Job).copied(),
            waits_by_kind: report.waits.by_kind.clone(),
            waits_by_tier: report.waits.by_tier.clone(),
            to_end_by_kind: report.completion.by_kind.clone(),
            mean_to_end_by_kind: report.completion_mean.clone(),
            makespan: report.makespan,
            finished: report.finished,
            unstarted: report.unstarted,
            unended: report.unended,
            too_large: report.too_large,
            lost: Lost {
                stops: report.stops,
                protection_stops: report.protection.stops(),
                oom_kills: report.oom_kills,
                pauses: report.pauses,
                seconds: report.lost_seconds,
                foreseen: report.foreseen_stops,
                overruns: report.overruns.runs,
            },
            in_swap: report.past_ram,
        }
    }

    /// The scorecard as lines for people to read.
    pub fn render(&self) -> String {
        let mut text = String::new();
        if let Some(busy) = self.cpu_busy {
            let _ = writeln!(text, "CPU busy            {:.0}%", busy * 100.0);
        }
        if let Some(idle) = self.cores_idle_beside_waits {
            let _ = writeln!(
                text,
                "Idle beside waits   {:.1}% of the cores",
                idle * 100.0
            );
        }
        let _ = writeln!(
            text,
            "Waited, idle cores  {}",
            duration(self.waited_beside_idle_cores)
        );
        for (reason, seconds) in &self.held_beside_idle_cores {
            let _ = writeln!(text, "  {:<17} {}", name(reason), duration(*seconds));
        }
        if let Some(jobs) = self.ci_jobs {
            let _ = writeln!(
                text,
                "CI job to its end   p50 {}, p90 {}",
                duration(jobs.p50),
                duration(jobs.p90)
            );
        }
        let waits = |text: &mut String, title: &str, rows: Vec<(String, &Stats)>| {
            let _ = writeln!(text, "{title:<19} p50/p90");
            for (row, stats) in rows {
                let (p50, p90) = (duration(stats.p50), duration(stats.p90));
                let _ = writeln!(text, "  {row:<17} {p50}/{p90}");
            }
        };
        let kinds = self
            .waits_by_kind
            .iter()
            .map(|(kind, stats)| (name(kind), stats));
        waits(&mut text, "Wait by kind", kinds.collect());
        let tiers = self
            .waits_by_tier
            .iter()
            .map(|(tier, stats)| (name(tier), stats));
        waits(&mut text, "Wait by tier", tiers.collect());
        let lost = self.lost;
        let _ = writeln!(
            text,
            "Lost work           {} stops, {} protection stops, {} OOM kills, {} overruns",
            lost.stops, lost.protection_stops, lost.oom_kills, lost.overruns
        );
        let _ = writeln!(
            text,
            "Done again          {}, {} pauses, {} stops foreseen",
            duration(lost.seconds),
            lost.pauses,
            lost.foreseen
        );
        let _ = writeln!(
            text,
            "Ended               {} finished, {} too large, {} never started, {} never ended",
            self.finished, self.too_large, self.unstarted, self.unended
        );
        let _ = writeln!(
            text,
            "In swap             {:.1} GiB·h past RAM",
            gib_hours(self.in_swap)
        );
        text
    }
}

#[cfg(test)]
mod tests;
