use std::{fmt::Write, time::Duration};
use tokio::time::Instant;

use shoal_schedule::pressure::{Cause, Evidence, Missing, Pressure, Whose};

use crate::log;
use crate::process::load::{MemoryPressure, MemoryReading, Stall, WorkMemory};

const REPEAT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Level {
    Warning,
    Stop,
}

impl Level {
    fn of(pressure: MemoryPressure) -> Option<Self> {
        if pressure.past_stop() {
            Some(Self::Stop)
        } else if pressure.warning {
            Some(Self::Warning)
        } else {
            None
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Warning => "warning",
            Self::Stop => "stop",
        }
    }
}

#[derive(Default)]
pub(super) struct PressureLog {
    last: Option<(Instant, Level)>,
}

impl PressureLog {
    /// `swap_in` is in pages per second since the previous reading.
    pub(super) fn observe(
        &mut self,
        now: Instant,
        reading: &MemoryReading,
        swap_in: Option<f64>,
        judged: Pressure,
    ) {
        if let Some(level) = self.due(now, reading.pressure) {
            log!(
                "memory past its {} level: {}; {}",
                level.name(),
                describe(reading, swap_in),
                verdict(judged)
            );
        }
    }

    fn due(&mut self, now: Instant, pressure: MemoryPressure) -> Option<Level> {
        let Some(level) = Level::of(pressure) else {
            self.last = None;
            return None;
        };
        if let Some((at, logged)) = self.last
            && level <= logged
            && now.duration_since(at) < REPEAT
        {
            return None;
        }
        self.last = Some((now, level));
        Some(level)
    }
}

/// macOS reads neither swap nor `swap_in`.
fn describe(reading: &MemoryReading, swap_in: Option<f64>) -> String {
    let mut text = format!("{:.1}% in use", reading.memory.used_percent());
    if let Some(swap) = reading.swap {
        let _ = write!(text, ", swap {:.1}% in use", swap.used_percent());
    }
    let _ = write!(text, ", {}", stall(reading.stall));
    if let Some(rate) = swap_in {
        let _ = write!(text, ", {rate:.0} pages swapped in per second");
    }
    match reading.work {
        Some(WorkMemory::Read {
            memory,
            stall: work,
            ..
        }) => {
            let _ = write!(
                text,
                "; Shoal's work {:.1}% of its limit, {}",
                memory.used_percent(),
                stall(work)
            );
        }
        Some(WorkMemory::Unread) => text.push_str("; Shoal's work unread"),
        None => {}
    }
    text
}

fn verdict(judged: Pressure) -> String {
    match judged {
        Pressure::Calm => "memory is to spare".to_owned(),
        Pressure::Harmless(cause) => format!("harmless: {}", harmless(cause)),
        Pressure::Tight { whose, evidence } => {
            format!("{} short: {}", side(whose), shown(evidence))
        }
        Pressure::Harmful { whose, evidence } => {
            format!("harmful, {} short: {}", side(whose), shown(evidence))
        }
        Pressure::Unknown(missing) => format!("counted as short: {}", unknown(missing)),
    }
}

fn harmless(cause: Cause) -> &'static str {
    match cause {
        Cause::OwnCap => "a control group is at a cap of its own",
        Cause::Compaction => "the kernel compacts memory",
        Cause::Turnover => "page cache turns over",
        Cause::Unexplained => "memory is to spare",
    }
}

fn side(whose: Whose) -> &'static str {
    match whose {
        Whose::Host => "the machine is",
        Whose::Work => "Shoal's work is",
    }
}

fn shown(evidence: Evidence) -> String {
    match evidence {
        Evidence::PastLimit => "memory in use is past its stop level".to_owned(),
        Evidence::Native => "macOS reports it".to_owned(),
        Evidence::InUse => "memory in use is past its recovery level".to_owned(),
        Evidence::ReadBack { returned } => {
            format!(
                "{} MiB came back from disk within ten seconds",
                returned >> 20
            )
        }
    }
}

fn unknown(missing: Missing) -> &'static str {
    match missing {
        Missing::Memory => "memory was not read",
        Missing::Work => "Shoal's work was not read",
        Missing::Flow => "the kernel's reclaim counts are missing",
    }
}

fn stall(stall: Option<Stall>) -> String {
    match stall {
        Some(stall) => format!(
            "stall some {:.2}% full {:.2}% over ten seconds",
            stall.some_avg10, stall.full_avg10
        ),
        None => "no stall reading".to_owned(),
    }
}

#[cfg(test)]
mod tests;
