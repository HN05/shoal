//! Times a pass over long queues of generated builds, in an optimized build:
//! `cargo run --release -p shoal-schedule --example plan_cost`.
use std::{
    hint::black_box,
    time::{Duration, Instant},
};

use shoal_core::outln;
use shoal_curves::{Band, Demand, PROFILE_STEP, Profile};
use shoal_protocol::time::UnixTime;
use shoal_schedule::plan::{Agents, Change, Kind, Need, Room, Running, Shared, Waiting, plan};

const NOW: UnixTime = UnixTime::from_seconds(1_798_000_000);
const QUEUES: u64 = 200;

fn main() {
    outln!("waiting  overdue  late  median ms  p99 ms");
    for (waits, overdue) in [
        (50, 2),
        (50, 50),
        (500, 2),
        (500, 50),
        (500, 100),
        (500, 150),
        (500, 200),
        (500, 250),
        (500, 300),
        (500, 500),
    ] {
        for late in [false, true] {
            let mut took: Vec<Duration> = (1..=QUEUES)
                .map(|seed| time_pass(&mut Random(seed * 7919), waits, overdue, late))
                .collect();
            took.sort();
            let at = |percent: usize| took[took.len() * percent / 100].as_secs_f64() * 1000.0;
            let (median, p99) = (at(50), at(99));
            outln!("{waits:>7}  {overdue:>7}  {late:>5}  {median:>8.1}  {p99:>6.1}");
        }
    }
}

fn time_pass(random: &mut Random, waits: usize, overdue: usize, late: bool) -> Duration {
    let running: Vec<Running> = (0..4)
        .map(|_| Running {
            need: need(random, 3000),
            kind: Kind::Build,
            started: NOW,
        })
        .collect();
    let waiting: Vec<Waiting> = (0..waits)
        .map(|place| Waiting {
            need: need(random, 6000),
            unfamiliar: false,
            overdue_since: (place < overdue).then_some(NOW + Duration::from_secs(1)),
            late,
            grown: false,
            cleared: false,
        })
        .collect();
    let room = Room {
        memory: 20 << 30,
        swap: 2 << 30,
        millicores: None,
        free: 6 << 30,
        agents: Agents {
            memory: 2 << 30,
            millicores: 0,
        },
        shared: Shared::shown_by(3, 10),
    };
    let began = Instant::now();
    black_box(plan(room, &running, &waiting));
    began.elapsed()
}

/// A build of up to `most` MiB that lasts 10 minutes to over half an hour.
fn need(random: &mut Random, most: u64) -> Need {
    let steps = 20 + random.below(200);
    let top = 100 + random.below(most);
    let likely: Vec<u64> = (0..steps)
        .map(|step| (top * (step % 40 + 10) / 50 + random.below(50)) << 20)
        .collect();
    let high = (likely.iter())
        .map(|likely| likely + (random.below(top) << 20))
        .collect();
    Need {
        demand: Demand {
            memory: Band {
                likely: Profile::new(likely, top << 19),
                high: Profile::new(high, top << 20),
            },
            millicores: None,
        },
        lasts: Some(PROFILE_STEP * (steps as u32 + 30)),
        change: Some(Change(random.below(8) as u32)),
    }
}

/// Xorshift, which gives every run the same queues.
struct Random(u64);

impl Random {
    fn below(&mut self, bound: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % bound
    }
}
