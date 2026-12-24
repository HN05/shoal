use std::time::Duration;

/// The memory a run held in each step of `step` from its start.
#[derive(Debug, Clone, Copy)]
pub struct Held<'a> {
    pub step: Duration,
    pub memory: &'a [u64],
}

/// How much runs grew by within the time Shoal takes to respond: from their
/// start, and from every later step, the least first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Growths {
    from_start: Vec<u64>,
    later: Vec<u64>,
}

impl Growths {
    pub fn within<'a>(response: Duration, runs: impl IntoIterator<Item = Held<'a>>) -> Self {
        let mut growths = Self::default();
        for run in runs {
            growths.add(response, run);
        }
        growths.from_start.sort_unstable();
        growths.later.sort_unstable();
        growths
    }

    fn add(&mut self, response: Duration, run: Held) {
        if run.step.is_zero() {
            return;
        }
        let steps = response.as_nanos().div_ceil(run.step.as_nanos());
        let steps = usize::try_from(steps).unwrap_or(usize::MAX);
        let most = |from: usize| {
            let reached = run.memory[from..].iter().take(steps.saturating_add(1));
            reached.copied().max().unwrap_or(0)
        };
        if !run.memory.is_empty() {
            self.from_start.push(most(0));
        }
        let later = run.memory.iter().enumerate();
        self.later
            .extend(later.map(|(from, holds)| most(from) - holds));
    }

    pub fn merged<'a>(all: impl IntoIterator<Item = &'a Self>) -> Self {
        let mut merged = Self::default();
        for growths in all {
            merged.from_start.extend(&growths.from_start);
            merged.later.extend(&growths.later);
        }
        merged.from_start.sort_unstable();
        merged.later.sort_unstable();
        merged
    }

    /// What `coverage` of the runs grew by at most from their start, none
    /// without a run.
    pub fn from_start(&self, coverage: Coverage) -> Option<u64> {
        coverage.of(&self.from_start)
    }

    /// What `coverage` of the later steps grew by at most, none without a
    /// step.
    pub fn later(&self, coverage: Coverage) -> Option<u64> {
        coverage.of(&self.later)
    }

    pub fn len(&self) -> usize {
        self.later.len()
    }

    pub fn is_empty(&self) -> bool {
        self.later.is_empty()
    }
}

/// The share of the recorded growth that the reserve covers. Lost work raises
/// it to all of it at once. Each calm response that held a build back takes it
/// halfway to the share that last lost work.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Coverage {
    share: f64,
    /// The share that last lost work, none before any did.
    lost_at: f64,
}

impl Default for Coverage {
    fn default() -> Self {
        Self {
            share: 1.0,
            lost_at: 0.0,
        }
    }
}

impl Coverage {
    pub fn lost_work(&mut self) {
        // What is lost beside a full reserve says nothing of a smaller one.
        if self.share < 1.0 {
            self.lost_at = self.share;
        }
        self.share = 1.0;
    }

    /// A build waited for the reserve alone, and nothing was lost. The share
    /// that lost work gives up one of the `of` recorded steps, so work that
    /// changed counts anew in time.
    pub fn held_in_calm(&mut self, of: usize) {
        self.share = self.share.midpoint(self.lost_at);
        self.lost_at = (self.lost_at - 1.0 / of.max(1) as f64).max(0.0);
    }

    fn of(self, sorted: &[u64]) -> Option<u64> {
        let last = sorted.len().checked_sub(1)?;
        let index = (last as f64 * self.share).ceil() as usize;
        sorted.get(index.min(last)).copied()
    }

    pub fn share(self) -> f64 {
        self.share
    }
}

/// What builds that grow independently grow by together, the root of the sum
/// of their squares: seldom do all of them grow the most at once.
pub(super) fn pooled(growths: impl IntoIterator<Item = u64>) -> u64 {
    let squares: f64 = (growths.into_iter())
        .map(|growth| growth as f64 * growth as f64)
        .sum();
    squares.sqrt().ceil() as u64
}
