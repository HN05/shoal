//! Memory over the steps ahead of now, which admission adds up across the
//! running and waiting work it plans. `docs/design/queue.md` gives the rule
//! under Memory over time.
use std::{ops::Range, time::Duration};

/// How long each step of a profile lasts.
pub const PROFILE_STEP: Duration = Duration::from_secs(10);

/// The most steps a profile holds, two hours from now. Past them it holds
/// the most that any later step would.
pub const PROFILE_STEPS: usize = 720;

/// The bytes a run holds in each step from now, the most of each step, and
/// what it holds past the last of them for as long as admission looks
/// ahead.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Profile {
    steps: Vec<u64>,
    after: u64,
}

impl Profile {
    /// `bytes` in every step.
    pub fn flat(bytes: u64) -> Self {
        Self {
            steps: Vec::new(),
            after: bytes,
        }
    }

    /// The bytes of each of `steps` from now, then `after`. A step past
    /// [`PROFILE_STEPS`] raises what the profile holds after them.
    pub fn new(mut steps: Vec<u64>, after: u64) -> Self {
        let beyond = steps.split_off(steps.len().min(PROFILE_STEPS));
        Self {
            steps,
            after: beyond.into_iter().fold(after, u64::max),
        }
        .trimmed()
    }

    /// The profile of `spans` of time from now, each holding a number of
    /// bytes: each step holds the most of the spans it overlaps, and
    /// nothing where none does, then `after`.
    pub(crate) fn of_spans(
        spans: impl IntoIterator<Item = (Range<Duration>, u64)>,
        after: u64,
    ) -> Self {
        let mut steps: Vec<u64> = Vec::new();
        let mut beyond = after;
        for (span, bytes) in spans {
            for step in steps_overlapping(span) {
                match steps.get_mut(step) {
                    Some(held) => *held = (*held).max(bytes),
                    None if step < PROFILE_STEPS => {
                        steps.resize(step, 0);
                        steps.push(bytes);
                    }
                    None => beyond = beyond.max(bytes),
                }
            }
        }
        Self {
            steps,
            after: beyond,
        }
        .trimmed()
    }

    /// The profile of `values` from now, each lasting `step`, then `after`.
    pub(crate) fn of_steps(
        values: impl IntoIterator<Item = u64>,
        step: Duration,
        after: u64,
    ) -> Self {
        let spans = (values.into_iter().enumerate()).map(|(index, bytes)| {
            let start = step * u32::try_from(index).unwrap_or(u32::MAX);
            (start..start + step, bytes)
        });
        Self::of_spans(spans, after)
    }

    /// The bytes it holds in the step `step` from now.
    pub fn at(&self, step: usize) -> u64 {
        self.steps.get(step).copied().unwrap_or(self.after)
    }

    /// How many steps it tells apart before it holds the same from then on.
    pub fn len(&self) -> usize {
        self.steps.len()
    }

    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }

    /// The most it holds in any step.
    pub fn highest(&self) -> u64 {
        self.steps.iter().copied().fold(self.after, u64::max)
    }

    /// Each step's bytes as `bytes` gives them.
    pub fn map(&self, bytes: impl Fn(u64) -> u64) -> Self {
        Self {
            steps: self.steps.iter().map(|held| bytes(*held)).collect(),
            after: bytes(self.after),
        }
        .trimmed()
    }

    /// What both profiles hold together in each step.
    pub fn plus(&self, other: &Profile) -> Self {
        let steps = self.len().max(other.len());
        Self {
            steps: (0..steps)
                .map(|step| self.at(step).saturating_add(other.at(step)))
                .collect(),
            after: self.after.saturating_add(other.after),
        }
        .trimmed()
    }

    /// The profile with no step above `most`.
    pub fn capped(&self, most: u64) -> Self {
        self.map(|held| held.min(most))
    }

    /// The profile with no step below `least`.
    pub fn at_least(&self, least: u64) -> Self {
        self.map(|held| held.max(least))
    }

    /// The profile of a run that holds `bytes` now, which its first step
    /// holds at least.
    pub fn holding_now(mut self, bytes: u64) -> Self {
        if self.steps.is_empty() {
            self.steps.push(self.after);
        }
        self.steps[0] = self.steps[0].max(bytes);
        self.trimmed()
    }

    /// The profile of a run that holds `holding` until `by` from now, then
    /// what this one holds, that much later.
    pub fn deferred(&self, by: Duration, holding: u64) -> Self {
        let waits = by.as_millis() / PROFILE_STEP.as_millis();
        let waits = usize::try_from(waits)
            .unwrap_or(usize::MAX)
            .min(PROFILE_STEPS);
        let mut steps = vec![holding; waits];
        steps.extend(self.steps.iter().copied());
        Self::new(steps, self.after)
    }

    /// The profile without the last steps that hold what it holds after
    /// them, so profiles that hold the same in every step are equal.
    fn trimmed(mut self) -> Self {
        while self.steps.last() == Some(&self.after) {
            self.steps.pop();
        }
        self
    }
}

/// The steps from now that `span` overlaps: none for an empty span.
fn steps_overlapping(span: Range<Duration>) -> Range<usize> {
    let step = PROFILE_STEP.as_millis();
    let first = span.start.as_millis() / step;
    let end = span.end.as_millis().div_ceil(step);
    let index = |step: u128| usize::try_from(step).unwrap_or(usize::MAX);
    index(first)..index(end)
}

#[cfg(test)]
mod tests;
