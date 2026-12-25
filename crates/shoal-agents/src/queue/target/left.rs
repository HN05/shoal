use std::time::Duration;

use shoal_curves::{PROFILE_STEP, Profile};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Left {
    steps: Vec<i128>,
    after: i128,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Overrun {
    pub bytes: u64,
    pub steps: usize,
}

impl Overrun {
    pub fn of(bytes: u64, lasts: Duration) -> Self {
        let steps = lasts.as_millis() / PROFILE_STEP.as_millis();
        Self {
            bytes,
            steps: usize::try_from(steps).unwrap_or(usize::MAX),
        }
    }
}

impl Left {
    pub fn flat(bytes: i128) -> Self {
        Self {
            steps: Vec::new(),
            after: bytes,
        }
    }

    pub fn add(&mut self, profile: &Profile) {
        self.apply(profile, |left, bytes| left + bytes);
    }

    pub fn sub(&mut self, profile: &Profile) {
        self.apply(profile, |left, bytes| left - bytes);
    }

    pub fn add_flat(&mut self, bytes: i128) {
        self.steps.iter_mut().for_each(|left| *left += bytes);
        self.after += bytes;
    }

    pub fn take_all(&mut self) {
        self.steps
            .iter_mut()
            .for_each(|left| *left = (*left).min(0));
        self.after = self.after.min(0);
    }

    pub fn share_of(&self, taken: &Left) -> Left {
        self.zip_with(taken, |left, taken| taken.clamp(0, left.max(0)))
    }

    pub fn plus(&self, other: &Left) -> Left {
        self.zip_with(other, |left, other| left + other)
    }

    pub fn minus(&self, other: &Left) -> Left {
        self.zip_with(other, |left, other| left - other)
    }

    fn zip_with(&self, other: &Left, combine: impl Fn(i128, i128) -> i128) -> Left {
        let horizon = self.steps.len().max(other.steps.len());
        Left {
            steps: (0..horizon)
                .map(|step| combine(self.at(step), other.at(step)))
                .collect(),
            after: combine(self.after, other.after),
        }
    }

    pub fn least(&self) -> i128 {
        self.steps.iter().copied().fold(self.after, i128::min)
    }

    pub fn fits(&self, cost: &Profile, overrun: Overrun) -> bool {
        let horizon = self.steps.len().max(cost.len());
        let mut over = 0;
        for step in 0..horizon {
            let spare = self.at(step) - i128::from(cost.at(step));
            if spare > 0 {
                over = 0;
                continue;
            }
            over += 1;
            if spare <= -i128::from(overrun.bytes) || over > overrun.steps {
                return false;
            }
        }
        self.after > i128::from(cost.at(horizon))
    }

    pub fn holds(&self, cost: &Profile, kept: i128) -> bool {
        let horizon = self.steps.len().max(cost.len());
        (0..=horizon).all(|step| i128::from(cost.at(step)) <= self.at(step) - kept)
    }

    fn at(&self, step: usize) -> i128 {
        self.steps.get(step).copied().unwrap_or(self.after)
    }

    fn apply(&mut self, profile: &Profile, combine: impl Fn(i128, i128) -> i128) {
        if self.steps.len() < profile.len() {
            self.steps.resize(profile.len(), self.after);
        }
        for (step, left) in self.steps.iter_mut().enumerate() {
            *left = combine(*left, i128::from(profile.at(step)));
        }
        self.after = combine(self.after, i128::from(profile.at(self.steps.len())));
    }
}

#[cfg(test)]
mod tests;
