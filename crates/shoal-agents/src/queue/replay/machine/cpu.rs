use std::collections::VecDeque;
use std::time::Duration;

use shoal_protocol::time::UnixTime;

use crate::capacity;
use crate::config::overload::Overload;
use crate::queue::replay::Cpu;

#[derive(Debug)]
pub(super) struct Cores {
    cpu: Cpu,
    used: VecDeque<(UnixTime, Duration, u64)>,
}

impl Cores {
    pub(super) fn new(cpu: Cpu) -> Self {
        Self {
            cpu,
            used: VecDeque::new(),
        }
    }

    pub(super) fn agent_millicores(&self) -> u64 {
        u64::from(self.cpu.agent_millicores)
    }

    pub(super) fn capacity(&self) -> u64 {
        u64::from(self.cpu.cores) * 1000
    }

    /// The same share for every piece once the demand passes the cores.
    pub(super) fn share(&self, demand: u64) -> f64 {
        match demand > self.capacity() {
            true => self.capacity() as f64 / demand as f64,
            false => 1.0,
        }
    }

    pub(super) fn record(
        &mut self,
        (at, step): (UnixTime, Duration),
        used: u64,
        overload: &Overload,
    ) {
        self.used.push_back((at, step, used.min(self.capacity())));
        let window_start = at + step - Self::window(overload);
        while (self.used.front()).is_some_and(|(start, ..)| *start < window_start) {
            self.used.pop_front();
        }
    }

    /// The replay leaves out the work before its first step, so the CPU reads
    /// idle there.
    pub(super) fn reading(&self, overload: &Overload) -> capacity::Cpu {
        let window = Self::window(overload).as_secs_f64().max(1.0);
        let used: f64 = (self.used.iter())
            .map(|(_, step, used)| *used as f64 * step.as_secs_f64())
            .sum();
        capacity::Cpu {
            busy: Some(used * 100.0 / (self.capacity().max(1) as f64 * window)),
            level: overload.warning.cpu_used_percent,
        }
    }

    pub(super) fn busy_over(&self, span: Duration) -> u64 {
        let mut left = span;
        let (mut used, mut over) = (0.0, 0.0);
        for (_, step, busy) in self.used.iter().rev() {
            if left.is_zero() {
                break;
            }
            used += *busy as f64 * step.as_secs_f64();
            over += step.as_secs_f64();
            left = left.saturating_sub(*step);
        }
        (used / f64::max(over, 1.0)) as u64
    }

    fn window(overload: &Overload) -> Duration {
        Duration::from_secs(overload.warning.cpu_sustained_seconds)
    }
}
