//! How the demands of recorded runs hold together, where runs of one
//! command are laid beside one another.
use shoal_curves::Demand;

use super::*;

/// How many runs run at once.
const AT_ONCE: usize = 3;

/// The runs between two laid beside each other, so that few of them share
/// most of the runs they are foreseen from.
const APART: usize = 7;

/// A run's demand foreseen a quarter into it, and the bytes it held in
/// each step from then on, none for one that nothing read.
struct Foreseen {
    demand: Demand,
    length: Duration,
    held: Vec<Option<u64>>,
}

impl Foreseen {
    fn of(mut forecast: Forecast, run: &FixtureRun) -> Option<Self> {
        let steps = run.curve.steps();
        let (before, after) = steps.split_at(steps.len().div_ceil(4));
        for (at, step) in before.iter().enumerate() {
            if let Some(step) = step {
                forecast.record(reading(run.curve.step(), at, step));
            }
        }
        let Outlook::Expected(expected) = forecast.outlook() else {
            return None;
        };
        Some(Self {
            demand: expected.demand(1),
            length: run.curve.step(),
            held: (after.iter())
                .map(|step| step.as_ref().map(|step| step.memory))
                .collect(),
        })
    }

    /// What it held `ahead`, none once it ended.
    fn held(&self, ahead: Duration) -> Option<u64> {
        let step = ahead.div_duration_f64(self.length) as usize;
        self.held.get(step).copied().flatten()
    }
}

/// The forecasts of `runs` from the runs before each alone.
fn foreseen(runs: &[FixtureRun]) -> Vec<Foreseen> {
    let mut history = RunHistory::default();
    let mut foreseen = Vec::new();
    for (earlier, run) in runs.iter().enumerate() {
        if earlier >= 5 && run.whole && !run.oom_killed && run.curve.steps().len() > 1 {
            let forecast = history.forecast(Asked::by_key(&test_command()));
            foreseen.extend(Foreseen::of(forecast, run));
        }
        record(&mut history, &test_command(), run.usage());
    }
    foreseen
}

/// How often runs at once stayed within what `Demand::together` foresaw,
/// and within the sum of what each was foreseen to stay within, both as
/// room above what they likely held.
fn together(foreseen: &[Foreseen]) -> [Foresaw; 2] {
    let (mut together, mut sum) = (Foresaw::default(), Foresaw::default());
    for first in 0..foreseen.len() {
        let beside = |nth: usize| &foreseen[(first + nth * APART) % foreseen.len()];
        let runs: Vec<&Foreseen> = (0..AT_ONCE).map(beside).collect();
        let demand = Demand::together(runs.iter().map(|run| &run.demand));
        for step in 0..60 {
            let ahead = PROFILE_STEP * u32::try_from(step).unwrap();
            let held: Option<u64> = runs.iter().map(|run| run.held(ahead)).sum();
            let Some(held) = held else { continue };
            let high = |run: &&Foreseen| run.demand.memory.high.at(step);
            let likely = demand.memory.likely.at(step) as f64;
            let above = |bytes: u64| (bytes as f64 - likely) / GIB;
            together.step(1.0, above(demand.memory.high.at(step)), above(held));
            sum.step(1.0, above(runs.iter().map(high).sum()), above(held));
        }
    }
    [together, sum]
}

#[test]
fn recorded_runs_at_once_stay_within_their_high_in_less_room_than_its_sum() {
    for runs in [
        Fixture::test_runs().runs,
        Fixture::test_affected_runs().runs,
    ] {
        let [together, sum] = together(&foreseen(&runs));

        assert!(together.held() > HIGH - 0.05, "{together:?}, {sum:?}");
        assert!(together.room() < sum.room() * 0.9, "{together:?}, {sum:?}");
    }
}
