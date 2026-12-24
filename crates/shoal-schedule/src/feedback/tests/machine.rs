//! A small machine that carries the decisions out, each `delay` steps after
//! it is made.
use std::collections::VecDeque;

use proptest::{collection::vec, option};

use super::*;

const LIMIT: u64 = 16;
/// Far more steps than the builds need one after another.
const PATIENCE: usize = 20_000;

#[derive(Debug, Clone)]
pub(super) struct Planned {
    arrives: usize,
    urgent: bool,
    memory: Vec<u64>,
    jobs: u32,
    /// The steps between which it holds the lock.
    locks: Option<(usize, usize)>,
}

#[derive(Debug, Clone)]
pub(super) struct Scenario {
    builds: Vec<Planned>,
    swap: u64,
    swaps_a_step: u64,
    pause_frees: u32,
    delay: usize,
    /// The steps after which a frozen build stops.
    pause_limit: usize,
    /// The growth the policy believes in, right or wrong.
    believed: u64,
    /// Whether the kernel kills builds while memory and swap are both full.
    kernel_kills: bool,
}

pub(super) fn scenario() -> impl Strategy<Value = Scenario> {
    let lock = option::of((0usize..6, 1usize..6))
        .prop_map(|lock| lock.map(|(from, steps)| (from, from + steps)));
    let build = (
        0usize..30,
        any::<bool>(),
        vec(0u64..20, 1..10),
        1u32..4,
        lock,
    )
        .prop_map(|(arrives, urgent, memory, jobs, locks)| Planned {
            arrives,
            urgent,
            memory,
            jobs,
            locks,
        });
    let frees = prop_oneof![Just(0u32), Just(1000), 0u32..1000];
    (
        vec(build, 1..7),
        0u64..24,
        0u64..8,
        frees,
        (0usize..4, 1usize..40),
        0u64..6,
        any::<bool>(),
    )
        .prop_map(
            |(builds, swap, swaps_a_step, pause_frees, waits, believed, kernel_kills)| Scenario {
                builds,
                swap,
                swaps_a_step,
                pause_frees,
                delay: waits.0,
                pause_limit: waits.1,
                believed,
                kernel_kills,
            },
        )
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Is {
    Ahead,
    Waiting,
    Running,
    Frozen,
    Stopping,
    Finished,
    TooLarge,
}

#[derive(Debug, Clone)]
struct Build {
    planned: Planned,
    is: Is,
    at: usize,
    idle: usize,
    frozen_for: usize,
    before: Before,
    swapped: u64,
    to_swap: u64,
    /// What it held as its tokens were withheld.
    withheld: Option<u64>,
    /// Whether it did half a step at withheld tokens.
    halfway: bool,
}

impl Build {
    fn holds(&self) -> u64 {
        match self.is {
            Is::Running | Is::Frozen | Is::Stopping => self.planned.memory[self.at] - self.swapped,
            _ => 0,
        }
    }

    fn locks(&self) -> bool {
        let inside = |(from, to): (usize, usize)| from <= self.at && self.at < to;
        self.holds_place() && self.planned.locks.is_some_and(inside)
    }

    fn holds_place(&self) -> bool {
        matches!(self.is, Is::Running | Is::Frozen | Is::Stopping)
    }

    fn stand(&self, delay: usize, pause_limit: usize) -> Option<Stand> {
        let jobs = self.planned.jobs;
        Some(match self.is {
            Is::Waiting => Stand::Waiting,
            Is::Running => Stand::Running {
                holds: self.holds(),
                tokens: match (jobs, self.withheld) {
                    (1, _) => Tokens::None,
                    (jobs, Some(held)) => Tokens::Withheld { jobs, held },
                    (jobs, None) => Tokens::Granted { jobs },
                },
                stalled: self.idle > delay + 1,
            },
            Is::Frozen => Stand::Frozen {
                resident: self.holds(),
                swapped: self.swapped,
                too_long: self.frozen_for > pause_limit,
            },
            Is::Stopping => Stand::Stopping,
            Is::Ahead | Is::Finished | Is::TooLarge => return None,
        })
    }

    fn restart(&mut self) {
        let reached = &self.planned.memory[..=self.at];
        let most = reached.iter().copied().max().max(self.before.held());
        self.before = Before::Stopped {
            held: most.unwrap_or(0),
        };
        self.is = Is::Waiting;
        self.at = 0;
        self.idle = 0;
        self.frozen_for = 0;
        self.swapped = 0;
        self.to_swap = 0;
        self.withheld = None;
        self.halfway = false;
    }
}

impl Scenario {
    /// Run the builds until each ended, else say where they stand.
    pub(super) fn run(&self) -> Result<(), String> {
        let mut builds: Vec<Build> = (self.builds.iter())
            .map(|planned| Build {
                planned: planned.clone(),
                is: Is::Ahead,
                at: 0,
                idle: 0,
                frozen_for: 0,
                before: Before::New,
                swapped: 0,
                to_swap: 0,
                withheld: None,
                halfway: false,
            })
            .collect();
        let mut under_way: VecDeque<(usize, Action)> = VecDeque::new();
        let mut settles = 0;
        for now in 0..PATIENCE {
            for build in &mut builds {
                if build.is == Is::Ahead && build.planned.arrives <= now {
                    build.is = Is::Waiting;
                }
            }
            if builds
                .iter()
                .all(|build| matches!(build.is, Is::Finished | Is::TooLarge))
            {
                return Ok(());
            }
            while under_way.front().is_some_and(|(due, _)| *due <= now) {
                let Some((_, action)) = under_way.pop_front() else {
                    break;
                };
                carry_out(&mut builds, &action);
            }
            let order = order(&builds);
            let decision = self.decide(&builds, &order, now < settles);
            for action in decision.actions {
                if matches!(action, Action::Start(_)) {
                    carry_out(&mut builds, &action);
                    continue;
                }
                settles = now + self.delay + 2;
                if let Action::Stop(id) = &action {
                    if order.first() == Some(&index(id)) {
                        return Err(format!("the first, {id}, was stopped"));
                    }
                    builds[index(id)].is = Is::Stopping;
                }
                under_way.push_back((now + self.delay, action));
            }
            self.advance(&mut builds);
            if self.kernel_kills {
                self.kill_out_of_memory(&mut builds);
            }
        }
        Err(format!("still there: {builds:#?}"))
    }

    fn decide(&self, builds: &[Build], order: &[usize], settling: bool) -> Decision {
        let stands: Vec<super::Build> = (order.iter())
            .filter_map(|index| {
                let build = &builds[*index];
                Some(super::Build {
                    id: index.to_string().into(),
                    band: if build.planned.urgent {
                        CHECKING
                    } else {
                        NORMAL
                    },
                    stand: build.stand(self.delay, self.pause_limit)?,
                    before: build.before,
                    growth: Some(self.believed),
                    to_show: (build.at <= self.delay).then_some(ONE_CORE),
                })
            })
            .collect();
        let used: u64 = builds.iter().map(|build| build.swapped).sum();
        let machine = Machine {
            in_use: builds.iter().map(Build::holds).sum(),
            freeing: (builds.iter())
                .filter(|build| build.holds_place())
                .map(|build| match build.is {
                    Is::Stopping => build.holds(),
                    _ => build.to_swap,
                })
                .sum(),
            start_below: LIMIT,
            limit: LIMIT,
            free_swap: self.swap.saturating_sub(used),
            swaps_in_time: self.swaps_a_step * (self.delay as u64 + 1),
            pause_frees: self.pause_frees,
            settling,
            ..machine()
        };
        decide(&machine, &stands)
    }

    fn kill_out_of_memory(&self, builds: &mut [Build]) {
        let holds: u64 = (builds.iter())
            .map(|build| build.holds() + build.swapped)
            .sum();
        if holds <= LIMIT + self.swap {
            return;
        }
        let largest = (builds.iter_mut())
            .filter(|build| build.is == Is::Running)
            .max_by_key(|build| build.holds());
        if let Some(killed) = largest {
            killed.restart();
            if let Some(held) = killed.before.held() {
                killed.before = Before::Killed { held };
            }
        }
    }

    fn advance(&self, builds: &mut [Build]) {
        let mut free = (self.swap).saturating_sub(builds.iter().map(|build| build.swapped).sum());
        let mut rate = self.swaps_a_step;
        for build in builds.iter_mut().filter(|build| build.is == Is::Frozen) {
            build.frozen_for += 1;
            let holds = build.holds() + build.swapped;
            let leaves = holds * u64::from(self.pause_frees) / u64::from(ALL_FREED);
            let moves = leaves.saturating_sub(build.swapped);
            let moved = build.to_swap.min(rate).min(free).min(moves);
            build.swapped += moved;
            build.to_swap = if moved == 0 { 0 } else { build.to_swap - moved };
            rate -= moved;
            free -= moved;
        }
        for index in 0..builds.len() {
            let enters = builds[index].planned.locks.is_some_and(|(from, to)| {
                (from..to).contains(&(builds[index].at + 1)) && !builds[index].locks()
            });
            let taken =
                (builds.iter().enumerate()).any(|(other, build)| other != index && build.locks());
            let build = &mut builds[index];
            if build.is != Is::Running {
                continue;
            }
            if build.swapped > 0 {
                build.swapped -= build.swapped.min(self.swaps_a_step.max(1));
                continue;
            }
            if enters && taken {
                build.idle += 1;
                continue;
            }
            build.idle = 0;
            if build.withheld.is_some() && !build.halfway {
                build.halfway = true;
                continue;
            }
            build.halfway = false;
            match build.at + 1 == build.planned.memory.len() {
                true => build.is = Is::Finished,
                false => build.at += 1,
            }
        }
    }
}

fn index(id: &QueueEntryId) -> usize {
    id.to_string().parse().unwrap_or(usize::MAX)
}

fn order(builds: &[Build]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..builds.len())
        .filter(|index| !matches!(builds[*index].is, Is::Ahead | Is::Finished | Is::TooLarge))
        .collect();
    order.sort_by_key(|index| {
        let planned = &builds[*index].planned;
        (!planned.urgent, planned.arrives, *index)
    });
    order
}

fn carry_out(builds: &mut [Build], action: &Action) {
    let (id, to) = match action {
        Action::Start(id) => (id, Is::Running),
        Action::Thaw(id) => (id, Is::Running),
        Action::Freeze(id) => (id, Is::Frozen),
        Action::Stop(id) => {
            return builds[index(id)].restart();
        }
        Action::FailTooLarge(id) => (id, Is::TooLarge),
        Action::Swap(id, bytes) => {
            builds[index(id)].to_swap = *bytes;
            return;
        }
        Action::WithholdTokens(id) => {
            let build = &mut builds[index(id)];
            build.withheld = Some(build.holds() + build.swapped);
            return;
        }
        Action::ReturnTokens(id) => {
            builds[index(id)].withheld = None;
            return;
        }
        Action::FreeOutside => return,
    };
    let build = &mut builds[index(id)];
    if !matches!(build.is, Is::Finished | Is::Stopping) {
        build.is = to;
        build.to_swap = 0;
        build.idle = 0;
        build.frozen_for = 0;
    }
}
