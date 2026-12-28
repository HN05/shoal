//! How often recorded runs finished within a time, against the chance
//! forecast from the runs before them alone.
use shoal_curves::Chance;

use super::*;

/// How long the runs had been active when each forecast was made. A run
/// counts at each age it reached, so none is picked by how long it took.
const AGES: [u64; 6] = [0, 60, 120, 300, 600, 900];

const BUDGETS: [u64; 6] = [60, 120, 300, 600, 900, 1200];

/// A forecast and what came of it.
#[derive(Debug, Clone, Copy)]
struct Made {
    age: u64,
    budget: u64,
    /// None where the run was unfamiliar.
    chance: Option<Chance>,
    /// How much longer the run was active, at least where it was cut short.
    left: u64,
    whole: bool,
}

fn made(runs: &[FixtureRun]) -> Vec<Made> {
    let mut made = Vec::new();
    let mut history = RunHistory::default();
    for (at, run) in runs.iter().enumerate() {
        if at >= 5 {
            made.extend(of_run(
                history.forecast(Asked::by_key(&test_command())),
                run,
            ));
        }
        record(&mut history, &test_command(), run.usage());
    }
    made
}

fn of_run(mut forecast: Forecast, run: &FixtureRun) -> Vec<Made> {
    let active = run.duration - run.pauses.iter().sum::<u64>();
    let length = run.curve.step();
    let mut steps = run.curve.steps().iter().enumerate().peekable();
    let mut made = Vec::new();
    for age in AGES.into_iter().filter(|age| *age == 0 || *age < active) {
        while let Some((at, step)) =
            steps.next_if(|(at, _)| age > 0 && length.as_secs() * *at as u64 <= age)
        {
            if let Some(step) = step {
                forecast.record(reading(length, at, step));
            }
        }
        let finish = match forecast.outlook() {
            Outlook::Expected(expected) => Some(expected.finish(1)),
            Outlook::Unfamiliar => None,
        };
        made.extend(BUDGETS.map(|budget| Made {
            age,
            budget,
            chance: (finish.as_ref()).map(|finish| finish.within(Duration::from_secs(budget))),
            left: active - age,
            whole: run.whole && !run.oom_killed,
        }));
    }
    made
}

/// The share of the runs of `made`, all of one budget, that finished within
/// it, by the product-limit estimate: a run cut short counts until it was.
fn finished(made: &[Made]) -> f64 {
    let mut ends: Vec<(u64, bool)> = made.iter().map(|made| (made.left, !made.whole)).collect();
    ends.sort_unstable();
    let budget = made[0].budget;
    let mut unfinished = 1.0;
    for (at, (left, cut)) in ends.iter().enumerate() {
        if *left <= budget && !cut {
            unfinished *= 1.0 - 1.0 / (ends.len() - at) as f64;
        }
    }
    1.0 - unfinished
}

/// The mean of the bounds of `made`.
fn foreseen(made: &[Made]) -> Chance {
    let mean = |bound: fn(&Chance) -> f64| {
        let bounds = made
            .iter()
            .filter_map(|made| made.chance.as_ref())
            .map(bound);
        bounds.sum::<f64>() / made.len() as f64
    };
    Chance {
        at_least: mean(|chance| chance.at_least),
        at_most: mean(|chance| chance.at_most),
    }
}

/// How the chances forecast for recorded runs compare with how often the
/// runs finished.
struct Calibration {
    /// Those that said something.
    known: Vec<Made>,
    unfamiliar: usize,
}

impl Calibration {
    fn of(fixture: &Fixture) -> Self {
        let (known, unfamiliar): (Vec<Made>, Vec<Made>) =
            (made(&fixture.runs).into_iter()).partition(|made| made.chance.is_some());
        Self {
            known,
            unfamiliar: unfamiliar.len(),
        }
    }

    /// How far the share that finished lies outside the bounds, on average
    /// over each age and budget, each weighed by its runs.
    fn missed_by(&self) -> f64 {
        let mut missed = 0.0;
        for age in AGES {
            for budget in BUDGETS {
                let made = self.of_budget(budget, |made| made.age == age);
                if made.is_empty() {
                    continue;
                }
                let (finished, foreseen) = (finished(&made), foreseen(&made));
                let outside = finished - finished.clamp(foreseen.at_least, foreseen.at_most);
                missed += outside.abs() * made.len() as f64;
            }
        }
        missed / self.known.len() as f64
    }

    /// The share that finished of the forecasts `which` picks.
    fn finished(&self, which: impl Fn(&Chance) -> bool) -> f64 {
        let picked = |made: &Made| made.chance.as_ref().is_some_and(&which);
        let of_budgets = BUDGETS.map(|budget| self.of_budget(budget, picked));
        let made: usize = of_budgets.iter().map(Vec::len).sum();
        let finished = (of_budgets.iter())
            .filter(|made| !made.is_empty())
            .map(|made| finished(made) * made.len() as f64);
        finished.sum::<f64>() / made as f64
    }

    fn of_budget(&self, budget: u64, which: impl Fn(&Made) -> bool) -> Vec<Made> {
        let made = self.known.iter().filter(|made| made.budget == budget);
        made.filter(|made| which(made)).copied().collect()
    }
}

/// `docs/design/queue.md` gives the figures under Forecasts.
#[test]
fn recorded_runs_finish_within_a_time_about_as_often_as_foreseen() {
    let fixtures = [
        (Fixture::test_runs(), 0.08),
        (Fixture::test_affected_runs(), 0.03),
    ];
    for (fixture, most) in fixtures {
        let calibration = Calibration::of(&fixture);

        assert!(calibration.unfamiliar * 50 < calibration.known.len());
        assert!(calibration.known.iter().any(|made| !made.whole));
        let missed_by = calibration.missed_by();
        assert!(missed_by < most, "{missed_by}");
        let likely = calibration.finished(|chance| chance.at_least >= 0.8);
        assert!(likely > 0.8, "{likely}");
        let unlikely = calibration.finished(|chance| chance.at_most <= 0.2);
        assert!(unlikely < 0.25, "{unlikely}");
    }
}

#[test]
fn a_run_cut_short_counts_as_unfinished_only_until_it_was() {
    let of = |left: u64, whole: bool| Made {
        age: 0,
        budget: 60,
        chance: None,
        left,
        whole,
    };

    assert_eq!(finished(&[of(30, true), of(90, true)]), 0.5);
    assert_eq!(finished(&[of(30, true), of(90, false)]), 0.5);
    assert_eq!(finished(&[of(10, false), of(30, true), of(90, true)]), 0.5);
}
