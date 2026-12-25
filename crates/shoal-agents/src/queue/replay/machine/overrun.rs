use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_protocol::time::UnixTime;
use shoal_schedule::overrun::{self, Ending, Margin, Overrun, Response, Run, Share};
use tokio::time::Instant;

use super::{Machine, State, Work};
use crate::overload::overruns::{self, Overruns, Sample};
use crate::queue::dispatch::PAUSE_LIMIT;
use crate::queue::waits::WaitKind;

/// The daemon's overload monitor follows them on a monotonic clock that the
/// replay's simulated clock moves here.
#[derive(Debug)]
pub(super) struct Watch {
    overruns: Overruns,
    start: (UnixTime, Instant),
}

impl Watch {
    pub(super) fn new(start: UnixTime) -> Self {
        Self {
            overruns: Overruns::default(),
            start: (start, Instant::now()),
        }
    }

    fn instant(&self, now: UnixTime) -> Instant {
        self.start.1 + now.duration_since(self.start.0)
    }
}

pub(super) struct Overrunning {
    pub(super) riding: bool,
    pub(super) left: Margin,
}

impl Machine {
    /// Swap on disk serves as the monitor's only reading of swap, memory never
    /// stalls, and no slice throttles the work.
    pub(super) fn follow_overrun(&mut self) -> Overrunning {
        let now = (self.overruns.instant(self.now), self.now);
        let judges = self.memory.swap.is_some_and(|swap| swap.judges_overlap);
        let overlap = if judges {
            self.judge_overlap(now.0)
        } else {
            None
        };
        let sample = Sample {
            past_stop: self.in_use() > self.memory.critical,
            throttled: false,
            keeps_free: 0,
            stalled: false,
            over: self.over_plan(),
            stall: None,
            swap_used: Some(self.swap_used()),
            overlap,
        };
        let mut overruns = std::mem::take(&mut self.overruns.overruns);
        let swap_free = self.free_swap().unwrap_or(0);
        let allowance = || (swap_free, overruns::allowance(&self.settings, swap_free));
        let rides = |left: Margin, over: u64| {
            let (_, ends) = self.weighed(&[]);
            let overrun = Overrun {
                bytes: over,
                margin: left,
                shedding: false,
                runs: Vec::new(),
                others: ends,
            };
            overrun::decide(&overrun) == Response::RideOut
        };
        let followed = overruns.follow(now, Some(&sample), allowance, rides);
        self.overruns.overruns = overruns;
        if let Some(ended) = &followed.ended {
            self.overlapping.ended(ended);
        }
        Overrunning {
            riding: followed.riding,
            left: followed.left,
        }
    }

    pub(super) fn choose_among(&self, ids: &[QueueEntryId], margin: Margin) -> Response {
        let (runs, others) = self.weighed(ids);
        overrun::choose(&Overrun {
            bytes: self.over_plan(),
            margin,
            shedding: false,
            runs,
            others,
        })
    }

    /// As on the machine, what runs past RAM shows in swap, which the overrun's
    /// margin counts.
    pub(super) fn over_plan(&self) -> u64 {
        let in_use = self.in_use();
        let in_ram = self.memory.swap.map_or(in_use, |swap| in_use.min(swap.ram));
        in_ram.saturating_sub(self.memory.work)
    }

    /// A pause pushes what a command holds to swap, so it frees memory only
    /// where free swap takes it.
    fn weighed(&self, ids: &[QueueEntryId]) -> (Vec<Run>, Vec<Ending>) {
        let cap = self.cap();
        let pause_room = self.free_swap().unwrap_or(u64::MAX);
        let ends_in = |work: &Work| {
            work.running_build(cap)
                .and_then(|running| running.ends_in())
        };
        let running = (self.work.iter()).filter(|work| matches!(work.state, State::Running { .. }));
        let (mut runs, mut others) = (Vec::new(), Vec::new());
        for work in running {
            let frees = work.holds();
            if work.measured() {
                let run = Run {
                    id: work.arrival.id.clone(),
                    ends_in: ends_in(work),
                    active: work.ran,
                    stop_frees: frees,
                    pause_frees: (frees <= pause_room).then_some(frees),
                    pause_limit: PAUSE_LIMIT,
                    kept: Share::NONE,
                };
                match ids.contains(&run.id) {
                    true => runs.push(run),
                    false => others.extend(ending(&run)),
                }
            } else if work.arrival.kind == WaitKind::Job
                && let Some(ends_in) = ends_in(work)
            {
                others.push(Ending { ends_in, frees });
            }
        }
        (runs, others)
    }
}

fn ending(run: &Run) -> Option<Ending> {
    Some(Ending {
        ends_in: run.ends_in?,
        frees: run.stop_frees,
    })
}
