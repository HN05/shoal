//! Whether memory stall means that memory is short. Tasks also stall while
//! page cache turns over, the kernel compacts memory, or a program outside
//! Shoal meets a cap of its own, and then stopping or holding work frees
//! nothing that they wait for. `docs/design/protection.md` gives the rule.

use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

use shoal_protocol::model::NativePressure;

/// What the kernel's ten-second stall averages cover. What caused a stall is
/// judged over the same time, so a sample between two shortages does not
/// excuse the stall they left.
pub const STALL_WINDOW: Duration = Duration::from_secs(10);

/// What the kernel counted since boot.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Flow {
    /// Rises whenever it evicts memory because this side ran short: the
    /// machine of free memory, or Shoal's work of room under its cap.
    pub evictions: u64,
    /// The bytes it evicted for that.
    pub reclaimed: u64,
    /// The bytes it evicted for any reason, `reclaimed` included, such as
    /// another control group meeting a cap of its own.
    pub reclaimed_in_all: u64,
    /// The bytes of those that were read back.
    pub returned: u64,
    /// The times a task waited for it to compact memory.
    pub compactions: u64,
}

/// One side's memory: the machine's, or Shoal's work's under its limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Side {
    pub total: u64,
    pub available: u64,
    /// None where the kernel does not count it.
    pub flow: Option<Flow>,
    /// Whether memory in use passed its stop level.
    pub past_limit: bool,
    /// Whether every task stalled past the stop level. None where nothing
    /// measures stall, so only memory in use tells.
    pub stalled: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Host {
    Unread,
    /// macOS judges its own memory, compression included: the level it
    /// reports past normal.
    Native(Option<NativePressure>),
    Read(Side),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Work {
    /// Shoal's work has no limit to read it against.
    Unlimited,
    Unread,
    Read(Side),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Whose {
    Host,
    Work,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Evidence {
    /// Memory in use passed its stop level.
    PastLimit,
    /// macOS reports pressure past normal.
    Native,
    /// Memory in use is past the level it recovers below, and where tasks
    /// stall, some was evicted.
    InUse,
    /// Most of what the kernel evicted came back between two samples, so
    /// tasks still use it. `returned` came back within the stall's window.
    ReadBack { returned: u64 },
}

/// Why tasks stall although memory is to spare.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cause {
    /// Memory came back that this side never evicted: a control group met a
    /// cap of its own.
    OwnCap,
    Compaction,
    /// The kernel evicted memory that mostly stayed out.
    Turnover,
    /// Nothing the kernel counted explains it, as after a shortage ended.
    Unexplained,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Missing {
    /// The machine's memory.
    Memory,
    /// Shoal's work against its limit.
    Work,
    /// The kernel's counts, or an earlier sample to count from.
    Flow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pressure {
    Calm,
    /// Tasks stall past the stop level, but memory is to spare.
    Harmless(Cause),
    /// Memory is short, though nothing passed a stop level.
    Tight {
        whose: Whose,
        evidence: Evidence,
    },
    Harmful {
        whose: Whose,
        evidence: Evidence,
    },
    /// Never calm: the levels alone decide, as though memory were short.
    Unknown(Missing),
}

/// Whether one side ran short of memory within the stall's window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shortage {
    Short(Evidence),
    Ample(Cause),
    Unknown(Missing),
}

impl Shortage {
    /// Whether a stall counts against the levels: unless memory is known to
    /// be to spare.
    pub fn heeds_stall(self) -> bool {
        !matches!(self, Self::Ample(_))
    }
}

/// What a sample found, which stands until the next is overdue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Assessment {
    pub at: Instant,
    pub host: Shortage,
    /// None where the work has no limit.
    pub work: Option<Shortage>,
    pub pressure: Pressure,
}

#[derive(Debug, Clone, Copy)]
struct Sample {
    at: Instant,
    past_recovery: bool,
    flow: Option<Flow>,
}

/// One side's samples over the stall's window.
#[derive(Debug, Default)]
struct History(VecDeque<Sample>);

impl History {
    /// Keep `side`, sampled at `at`, with the latest sample from before the
    /// window, which its counts start from.
    fn keep(&mut self, at: Instant, side: &Side, recovery_percent: u8) {
        self.0.push_back(Sample {
            at,
            past_recovery: used_at_least(side, recovery_percent),
            flow: side.flow,
        });
        while (self.0.get(1)).is_some_and(|next| at.duration_since(next.at) >= STALL_WINDOW) {
            self.0.pop_front();
        }
    }

    fn shortage(&self, side: &Side) -> Shortage {
        if side.stalled.is_none() {
            return Shortage::Ample(Cause::Unexplained);
        }
        let past_recovery = self.0.iter().any(|sample| sample.past_recovery);
        let Some(flow) = self.flow() else {
            return match past_recovery {
                true => Shortage::Short(Evidence::InUse),
                false => Shortage::Unknown(Missing::Flow),
            };
        };
        // However much is in use, a side that evicts nothing has enough.
        if flow.evictions > 0 && past_recovery {
            return Shortage::Short(Evidence::InUse);
        }
        if self.comes_back() {
            return Shortage::Short(Evidence::ReadBack {
                returned: flow.returned,
            });
        }
        Shortage::Ample(match flow {
            Flow {
                evictions: 0,
                returned: 1..,
                ..
            } => Cause::OwnCap,
            Flow {
                compactions: 1.., ..
            } => Cause::Compaction,
            Flow { evictions: 1.., .. } => Cause::Turnover,
            _ => Cause::Unexplained,
        })
    }

    /// What the kernel counted over the window. None while a sample in it
    /// lacks its counts, or a count fell, as in a slice made anew.
    fn flow(&self) -> Option<Flow> {
        let (first, last) = (self.0.front()?, self.0.back()?);
        if self.0.len() < 2 || self.0.iter().any(|sample| sample.flow.is_none()) {
            return None;
        }
        last.flow?.since(first.flow?)
    }

    /// Whether this side evicted what its tasks still use between any two
    /// samples in turn. Over the whole window, what the shortage evicted as
    /// it began would hide for seconds that it now comes back.
    fn comes_back(&self) -> bool {
        self.0.iter().zip(self.0.iter().skip(1)).any(|(one, next)| {
            let flow = one.flow.zip(next.flow);
            (flow.and_then(|(one, next)| next.since(one))).is_some_and(Flow::comes_back)
        })
    }
}

impl Flow {
    /// None where a count fell.
    pub(crate) fn since(self, earlier: Self) -> Option<Self> {
        Some(Self {
            evictions: self.evictions.checked_sub(earlier.evictions)?,
            reclaimed: self.reclaimed.checked_sub(earlier.reclaimed)?,
            reclaimed_in_all: (self.reclaimed_in_all).checked_sub(earlier.reclaimed_in_all)?,
            returned: self.returned.checked_sub(earlier.returned)?,
            compactions: self.compactions.checked_sub(earlier.compactions)?,
        })
    }

    /// Whether memory was evicted for want of room and most of it was read
    /// back, even if all that was evicted for other reasons came back too:
    /// what thrashes at its own cap does. How much reads available says
    /// nothing here, as it counts page cache that tasks may be using.
    pub(crate) fn comes_back(self) -> bool {
        let otherwise = self.reclaimed_in_all.saturating_sub(self.reclaimed);
        let returned = self.returned.saturating_sub(otherwise);
        self.evictions > 0 && returned > 0 && returned >= self.reclaimed / 2
    }
}

fn used_at_least(side: &Side, percent: u8) -> bool {
    let free = u128::from(100u8.saturating_sub(percent));
    u128::from(side.available) * 100 <= u128::from(side.total) * free
}

/// Follows the machine and Shoal's work from sample to sample.
#[derive(Debug, Default)]
pub struct Judge {
    host: History,
    work: History,
}

impl Judge {
    /// Judge a sample taken at `at`, where memory counts as recovered below
    /// `recovery_percent` in use.
    pub fn observe(
        &mut self,
        at: Instant,
        host: Host,
        work: Work,
        recovery_percent: u8,
    ) -> Assessment {
        let host_short = self.host(at, host, work, recovery_percent);
        let work_short = self.work(at, work, host_short, recovery_percent);
        let judged = [
            Some(host_pressure(host, host_short, recovery_percent)),
            match (work, work_short) {
                (Work::Read(side), Some(short)) => {
                    let used = used_at_least(&side, recovery_percent);
                    Some(side_pressure(Whose::Work, &side, short, used))
                }
                (_, short) => short.map(|_| Pressure::Unknown(Missing::Work)),
            },
        ];
        let pressure = judged.into_iter().flatten().max_by_key(|it| severity(*it));
        Assessment {
            at,
            host: host_short,
            work: work_short,
            pressure: pressure.unwrap_or(Pressure::Calm),
        }
    }

    fn host(&mut self, at: Instant, host: Host, work: Work, recovery_percent: u8) -> Shortage {
        let side = match host {
            Host::Read(side) => side,
            Host::Unread | Host::Native(_) => {
                self.host = History::default();
                return match host {
                    Host::Native(None) => Shortage::Ample(Cause::Unexplained),
                    Host::Native(Some(_)) => Shortage::Short(Evidence::Native),
                    _ => Shortage::Unknown(Missing::Memory),
                };
            }
        };
        self.host.keep(at, &side, recovery_percent);
        match (self.host.shortage(&side), work) {
            // The machine's stall counts the work's, so without the work's
            // reading nothing excuses it.
            (Shortage::Ample(_), Work::Unread) => Shortage::Unknown(Missing::Work),
            (short, _) => short,
        }
    }

    fn work(
        &mut self,
        at: Instant,
        work: Work,
        host: Shortage,
        recovery_percent: u8,
    ) -> Option<Shortage> {
        let Work::Read(side) = work else {
            self.work = History::default();
            return (work == Work::Unread).then_some(Shortage::Unknown(Missing::Work));
        };
        self.work.keep(at, &side, recovery_percent);
        Some(match (self.work.shortage(&side), host) {
            // The work also runs short where the machine does.
            (Shortage::Ample(_), Shortage::Short(_)) if side.stalled.is_some() => host,
            (short, _) => short,
        })
    }
}

fn severity(pressure: Pressure) -> u8 {
    match pressure {
        Pressure::Calm => 0,
        Pressure::Harmless(_) => 1,
        Pressure::Tight { .. } => 2,
        Pressure::Unknown(_) => 3,
        Pressure::Harmful { .. } => 4,
    }
}

fn host_pressure(host: Host, short: Shortage, recovery_percent: u8) -> Pressure {
    let (whose, evidence) = (Whose::Host, Evidence::Native);
    match host {
        Host::Unread => Pressure::Unknown(Missing::Memory),
        Host::Native(None) => Pressure::Calm,
        Host::Native(Some(NativePressure::Warning)) => Pressure::Tight { whose, evidence },
        Host::Native(Some(NativePressure::Critical)) => Pressure::Harmful { whose, evidence },
        Host::Read(side) => {
            let used = used_at_least(&side, recovery_percent);
            side_pressure(whose, &side, short, used)
        }
    }
}

/// `past_recovery` says whether memory in use is past its recovery level.
fn side_pressure(whose: Whose, side: &Side, short: Shortage, past_recovery: bool) -> Pressure {
    let stalled = side.stalled == Some(true);
    match short {
        _ if side.past_limit => Pressure::Harmful {
            whose,
            evidence: Evidence::PastLimit,
        },
        Shortage::Unknown(missing) => Pressure::Unknown(missing),
        Shortage::Short(evidence) if stalled => Pressure::Harmful { whose, evidence },
        Shortage::Short(evidence) => Pressure::Tight { whose, evidence },
        Shortage::Ample(cause) if stalled => Pressure::Harmless(cause),
        Shortage::Ample(_) if past_recovery => Pressure::Tight {
            whose,
            evidence: Evidence::InUse,
        },
        Shortage::Ample(_) => Pressure::Calm,
    }
}

#[cfg(test)]
mod tests;
