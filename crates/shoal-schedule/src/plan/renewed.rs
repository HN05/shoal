//! When a newer forecast of the same work changes its plan.
use std::time::Duration;

use shoal_curves::{Band, Demand, PROFILE_STEP, Profile};

use super::Need;

/// Amounts and times this share apart, as its inverse, plan alike: forecasts
/// miss by more.
const ALIKE: u64 = 20;

fn apart(one: u64, other: u64) -> bool {
    one.abs_diff(other) > one.max(other) / ALIKE
}

fn any_step(one: &Profile, other: &Profile, holds: impl Fn(u64, u64) -> bool) -> bool {
    (0..=one.len().max(other.len())).any(|step| holds(one.at(step), other.at(step)))
}

fn any_amount(one: &Demand, other: &Demand, holds: impl Fn(u64, u64) -> bool + Copy) -> bool {
    let bands = |one: &Band, other: &Band| {
        any_step(&one.likely, &other.likely, holds) || any_step(&one.high, &other.high, holds)
    };
    let cpu = |demand: &Demand| demand.millicores.clone().unwrap_or_else(no_cpu);
    bands(&one.memory, &other.memory) || bands(&cpu(one), &cpu(other))
}

fn no_cpu() -> Band {
    Band {
        likely: Profile::default(),
        high: Profile::default(),
    }
}

pub(super) fn demands_differ(one: &Demand, other: &Demand) -> bool {
    any_amount(one, other, apart)
}

/// Whether `one` needs more than `other` at any time.
pub(super) fn exceeds(one: &Demand, other: &Demand) -> bool {
    any_amount(one, other, |one, other| one > other)
}

/// Whether two times to the same end may change a plan.
pub fn times_differ(one: Option<Duration>, other: Option<Duration>) -> bool {
    match (one, other) {
        (Some(one), Some(other)) => {
            one.abs_diff(other) > PROFILE_STEP && apart(one.as_secs(), other.as_secs())
        }
        (one, other) => one != other,
    }
}

impl Need {
    /// Whether a plan may well differ between the two.
    pub fn differs(&self, other: &Self) -> bool {
        demands_differ(&self.demand, &other.demand) || times_differ(self.lasts, other.lasts)
    }
}
