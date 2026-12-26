//! What a run's own readings say of what it does next, where no earlier
//! run says it.
use super::{HIGH, MOST_STEPS, track::Point};

/// The fewest steps in which a share of [`HIGH`] can fail and still hold:
/// fewer would have to hold in every one.
const CHECKED: usize = 11;

/// The latest of a run's own steps, as many as [`MOST_STEPS`].
#[derive(Debug, Clone, Default)]
pub(super) struct Own(Vec<Point>);

/// An amount a run may use in a step ahead, by what it did so far.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Usual {
    /// What it uses now.
    pub(super) now: f64,
    /// The most it used over as long as the step lies ahead, and as much
    /// more than now as it grew over that time.
    pub(super) high: f64,
}

impl Own {
    pub(super) fn latest(points: &[Point]) -> Self {
        let older = points.len().saturating_sub(MOST_STEPS as usize);
        Self(points[older..].to_vec())
    }

    pub(super) fn steps(&self) -> usize {
        self.0.len()
    }

    /// The jobs it ran last.
    pub(super) fn jobs(&self) -> Option<u32> {
        self.0.iter().rev().find_map(|point| point.jobs)
    }

    /// What `amount` of its steps says of the step `lead` ahead, from 1;
    /// none where no step has one.
    pub(super) fn usual(
        &self,
        lead: usize,
        amount: impl Fn(&Point) -> Option<f64>,
    ) -> Option<Usual> {
        let from = self.0.len().saturating_sub(lead.saturating_add(1));
        let recent = || self.0[from..].iter().filter_map(&amount);
        let now = self.0.iter().rev().find_map(&amount)?;
        let most = recent().fold(now, f64::max);
        let least = recent().fold(now, f64::min);
        Some(Usual {
            now,
            high: most.max(now + (now - least)),
        })
    }

    /// Whether its readings say enough of it alone: whether what they said
    /// at half its age held for the share of [`HIGH`] of its steps since.
    pub(super) fn suffices(&self) -> bool {
        let half = Self(self.0[..self.0.len() / 2].to_vec());
        let since = &self.0[half.0.len()..];
        if since.len() < CHECKED || half.0.is_empty() {
            return false;
        }
        let memory = |point: &Point| point.read.then_some(point.memory as f64);
        let read = || {
            (1..)
                .zip(since)
                .filter_map(|(lead, point)| Some((lead, memory(point)?)))
        };
        let held = read().filter(|(lead, reached)| {
            (half.usual(*lead, memory)).is_some_and(|usual| *reached <= usual.high)
        });
        let (held, read) = (held.count(), read().count());
        read >= CHECKED && held as f64 >= HIGH * read as f64
    }
}
