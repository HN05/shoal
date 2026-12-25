use super::*;

const GIB: u64 = 1 << 30;

fn exact(jobs: u32, gib: f64) -> AtJobs {
    AtJobs {
        jobs,
        observation: Observation::Exact((gib * GIB as f64) as u64),
        request: None,
    }
}

fn stopped(jobs: u32, gib: f64) -> AtJobs {
    AtJobs {
        jobs,
        observation: Observation::AtLeast((gib * GIB as f64) as u64),
        request: None,
    }
}

/// The runs of each key, each with the jobs it ran or none, and each a
/// request of its own, named by its place.
#[derive(Debug)]
struct Keys(Vec<(&'static str, Option<u32>, Observation)>);

impl Keys {
    /// What a rerun of the latest run's request needs.
    fn latest_rerun(&self) -> ExecutionId {
        request(self.0.len() - 1)
    }
}

/// The request of the run at `at`.
fn request(at: usize) -> ExecutionId {
    format!("run {at}").into()
}

impl Runs for Keys {
    fn observed(&self, scope: Scope<'_>, _measure: Measure) -> Vec<Observed> {
        (self.0.iter().enumerate())
            .filter(|(_, (key, ..))| scope.holds(&command(key)))
            .map(|(at, (key, jobs, observation))| Observed {
                key: ("command".to_owned(), (*key).to_owned()),
                observation: *observation,
                jobs: *jobs,
                request: Some(request(at)),
            })
            .collect()
    }
}

fn command(name: &str) -> RunKey {
    RunKey::Command(shoal_protocol::runs::CommandKey::Named(name.to_owned()))
}

fn gib(bytes: u64) -> f64 {
    bytes as f64 / GIB as f64
}

#[test]
fn a_fit_separates_a_build_s_overhead_from_what_each_job_adds() {
    let runs = [(1, 5.0), (4, 8.0), (8, 12.0)].repeat(3);
    let runs: Vec<AtJobs> = runs
        .into_iter()
        .map(|(jobs, gib)| exact(jobs, gib))
        .collect();

    let fit = Fit::of(&runs).unwrap();

    assert_eq!((fit.base, fit.per_job), (4.0 * GIB as f64, GIB as f64));
    assert_eq!(fit.jobs, 8);
}

#[test]
fn one_run_far_from_the_rest_moves_the_fit_little() {
    let runs = [(1, 5.0), (2, 6.0), (4, 8.0), (8, 12.0)].repeat(3);
    let mut runs: Vec<AtJobs> = runs
        .into_iter()
        .map(|(jobs, gib)| exact(jobs, gib))
        .collect();
    runs.push(exact(8, 40.0));

    let fit = Fit::of(&runs).unwrap();

    assert!(gib(fit.per_job as u64) < 1.5, "{fit:?}");
}

#[test]
fn a_number_of_jobs_few_whole_runs_ran_sets_nothing() {
    let mut runs: Vec<AtJobs> = [3.0, 2.0, 4.0, 3.5].map(|gib| exact(1, gib)).into();
    runs.extend([exact(2, 7.5), exact(2, 7.0)]);

    let fit = Fit::of(&runs).unwrap();

    assert_eq!((fit.per_job, fit.jobs), (0.0, 1));
}

#[test]
fn runs_at_one_number_of_jobs_cost_no_more_per_job_up_to_it() {
    let runs = [exact(1, 5.0), exact(1, 6.0), exact(1, 7.0)];

    let fit = Fit::of(&runs).unwrap();

    assert_eq!(fit.per_job, 0.0);
    assert_eq!(fit.at(1), 6.0 * GIB as f64);
}

#[test]
fn a_fit_needs_three_whole_runs_at_one_number_of_jobs() {
    let runs = [exact(1, 5.0), stopped(4, 30.0), exact(4, 8.0)];
    assert_eq!(Fit::of(&runs), None);
}

#[test]
fn errors_are_per_job_against_the_runs_before_and_skip_runs_past_their_jobs() {
    let runs = [
        exact(2, 6.0),
        exact(2, 6.0),
        exact(2, 6.0),
        exact(2, 8.0),
        exact(4, 9.0),
    ];

    let errors = errors(&runs);

    assert_eq!(errors, vec![GIB as f64]);
}

#[test]
fn a_stopped_run_counts_as_an_error_only_past_the_fit() {
    let runs = [
        exact(1, 6.0),
        exact(1, 6.0),
        exact(1, 6.0),
        stopped(1, 4.0),
        stopped(1, 7.0),
    ];
    assert_eq!(errors(&runs), vec![GIB as f64]);
}

fn floors(runs: &[AtJobs]) -> Floors {
    Floors::of(runs.iter().map(|run| (Some(run.jobs), run.observation)))
}

#[test]
fn each_stop_holds_from_the_jobs_it_ran() {
    let floors = floors(&[exact(2, 6.0), stopped(8, 20.0), stopped(4, 14.0)]);

    let at = |jobs| gib(floors.at(jobs));
    assert_eq!(
        (at(2), at(4), at(7), at(8), at(16)),
        (0.0, 14.0, 14.0, 20.0, 20.0)
    );
}

#[test]
fn a_whole_run_clears_the_floors_of_its_jobs_and_fewer() {
    let smaller = floors(&[stopped(8, 20.0), stopped(2, 9.0), exact(4, 8.0)]);
    assert_eq!((gib(smaller.at(4)), gib(smaller.at(8))), (0.0, 20.0));

    let as_many = floors(&[stopped(8, 20.0), exact(8, 12.0)]);
    assert_eq!(as_many.at(16), 0);
}

#[test]
fn a_higher_stop_at_fewer_jobs_leaves_the_floor_of_more_jobs_to_its_own_clearing() {
    let floors = floors(&[stopped(8, 20.0), stopped(2, 25.0), exact(2, 6.0)]);
    assert_eq!((floors.at(2), gib(floors.at(8))), (0, 20.0));
}

#[test]
fn merged_floors_clear_only_past_the_most_jobs_they_hold_for() {
    let merged: Floors = [(1, 1), (4, 6), (8, 9)]
        .map(|(jobs, gib)| JobFloor {
            jobs,
            bytes: gib * GIB,
        })
        .into_iter()
        .collect();
    let cleared = |jobs| {
        let mut floors = merged;
        floors.ran(jobs);
        floors
    };
    assert_eq!(gib(cleared(4).at(8)), 9.0);
    assert_eq!(cleared(8).at(16), 0);
}

#[test]
fn only_a_later_whole_run_of_as_many_jobs_or_more_clears_a_stop() {
    let runs = [
        stopped(8, 20.0),
        exact(1, 1.0),
        stopped(2, 9.0),
        exact(4, 5.0),
    ];
    let runs: Vec<_> = runs
        .iter()
        .map(|run| (Some(run.jobs), run.observation))
        .collect();
    assert_eq!(uncleared_stops(&runs), vec![0]);
}

#[test]
fn a_floor_outlasts_the_runs_a_fit_reads() {
    let mut runs = vec![("rust", Some(8), Observation::AtLeast(20 * GIB))];
    runs.extend((0..OBSERVED_RUNS + 5).map(|_| ("rust", Some(1), Observation::Exact(GIB))));

    let model = job_model(&Keys(runs), &command("rust"), Some(&request(0))).unwrap();

    assert_eq!(model.floors.at(8), 20 * GIB);
}

#[test]
fn a_stop_whose_jobs_shoal_did_not_record_holds_from_one_job() {
    let floors = Floors::of([
        (Some(4), Observation::Exact(8 * GIB)),
        (None, Observation::AtLeast(15 * GIB)),
    ]);
    assert_eq!(floors.at(1), 15 * GIB);
}

#[test]
fn past_the_floors_kept_the_most_jobs_hold_from_fewer() {
    let floors: Floors = (1..=6)
        .map(|jobs| JobFloor {
            jobs,
            bytes: u64::from(jobs) * GIB,
        })
        .collect();

    assert_eq!(
        (gib(floors.at(1)), gib(floors.at(2)), gib(floors.at(5))),
        (1.0, 6.0, 6.0)
    );
}

/// The runs #5867 reports of `rust (fmt, clippy, test)`: 14 whole runs and
/// two protection stops whose jobs Shoal did not record, then six whole
/// runs at one job. Another key of the repository tells how far fits miss.
fn reported() -> Keys {
    let mut runs = Vec::new();
    let unknown = [
        9.0, 11.0, 14.0, 12.5, 16.0, 10.0, 13.0, 15.0, 11.8, 19.0, 12.0, 9.5, 17.0, 11.7,
    ];
    for peak in unknown {
        runs.push(("rust", None, Observation::Exact((peak * GIB as f64) as u64)));
    }
    for peak in [26.53, 26.06] {
        runs.push((
            "rust",
            None,
            Observation::AtLeast((peak * GIB as f64) as u64),
        ));
    }
    for peak in [5.91, 6.2, 6.46, 6.0, 6.3, 6.1] {
        runs.push((
            "rust",
            Some(1),
            Observation::Exact((peak * GIB as f64) as u64),
        ));
    }
    for (at, peak) in (0..20).zip([3.0, 3.5, 2.0, 4.0, 3.2, 1.0, 3.8, 2.6]) {
        runs.push((
            "test",
            Some(1 + at % 2),
            Observation::Exact((peak * GIB as f64) as u64),
        ));
    }
    Keys(runs)
}

#[test]
fn a_build_that_ran_one_job_is_predicted_at_one_job_by_those_runs() {
    let model = job_model(&reported(), &command("rust"), None).unwrap();

    assert_eq!(model.fitted_jobs, 1);
    assert_eq!(model.errors, EstimateSource::Repository);
    let at_one = gib(model.fitted(1) + model.margin(1));
    assert!((6.0..10.0).contains(&at_one), "{model:?}: {at_one} GiB");
}

#[test]
fn runs_without_recorded_jobs_make_no_model() {
    let keys = Keys(vec![
        ("rust", None, Observation::Exact(10 * GIB)),
        ("rust", None, Observation::Exact(12 * GIB)),
        ("rust", None, Observation::Exact(11 * GIB)),
    ]);
    assert_eq!(job_model(&keys, &command("rust"), None), None);
}

#[test]
fn a_key_with_enough_errors_of_its_own_reads_its_own() {
    let mut runs: Vec<_> = (0..40)
        .map(|at| {
            (
                "rust",
                Some(1 + at % 4),
                Observation::Exact((4 + at % 4) as u64 * GIB),
            )
        })
        .collect();
    runs.push(("test", Some(1), Observation::Exact(GIB)));
    let model = job_model(&Keys(runs), &command("rust"), None).unwrap();

    assert_eq!(model.errors, EstimateSource::Own);
    assert_eq!((gib(model.base), gib(model.per_job)), (3.0, 1.0));
    assert_eq!(model.margin_per_job, 0);
}

/// Each run of the recorded `test` command that recorded its jobs,
/// predicted from the runs before it: its peak, the jobs it ran, and what
/// the model at its jobs and the whole estimate predicted.
fn replayed() -> Vec<(u64, u32, Option<u64>, u64)> {
    let key = command("test");
    let mut history = super::super::RunHistory::default();
    let mut replayed = Vec::new();
    for run in super::super::recorded::Fixture::test_runs().runs {
        let jobs = run.curve.most_jobs();
        let whole = run.whole && !run.oom_killed;
        let estimate = history.expected(&key, None);
        if let (Some(jobs), Some(estimate), true) = (jobs, estimate, whole) {
            let model = job_model(&history, &key, None);
            let at_jobs = model
                .filter(|model| jobs <= model.fitted_jobs)
                .map(|model| model.fitted(jobs) + model.margin(jobs));
            replayed.push((run.peak_memory, jobs, at_jobs, estimate.memory));
        }
        history.record(&key, &run.usage());
    }
    replayed
}

#[test]
fn recorded_runs_mostly_peak_within_the_model_at_their_jobs() {
    let replayed = replayed();
    let fitted: Vec<_> = replayed.iter().filter(|run| run.2.is_some()).collect();
    let past: Vec<_> = (fitted.iter())
        .filter(|run| run.0 > run.2.unwrap())
        .collect();
    assert!(fitted.len() >= 15, "{} runs fitted", fitted.len());
    assert!(
        past.len() * 100 <= fitted.len() * 15,
        "{past:?} of {} past",
        fitted.len()
    );
}

#[test]
fn recorded_runs_at_one_job_are_predicted_at_far_less_than_their_whole_estimate() {
    let replayed = replayed();
    let latest = &replayed[replayed.len() - 10..];
    let model: u64 = latest.iter().filter_map(|run| run.2).sum();
    let whole: u64 = latest.iter().map(|run| run.3).sum();
    assert!(
        model * 10 < whole * 6,
        "{} GiB against {} GiB",
        gib(model),
        gib(whole)
    );
}

/// What `model` counts a run at `jobs` at, its floor included.
fn counted(model: &JobModel, jobs: u32) -> u64 {
    model.counted(jobs, model.per_job)
}

/// What admission counts a rerun of the latest run of `rust` at `jobs`
/// at from `keys`: by its model where its runs make one, else at its
/// whole estimate; none while that is unknown.
fn counted_next(keys: &Keys, jobs: u32) -> Option<u64> {
    let (key, latest) = (command("rust"), keys.latest_rerun());
    match job_model(keys, &key, Some(&latest)) {
        Some(model) => Some(counted(&model, jobs)),
        None => super::super::estimates::estimate(keys, &key, Some(&latest))
            .map(|estimate| estimate.memory),
    }
}

#[test]
fn a_stop_that_pushes_the_fit_out_of_its_window_leaves_the_whole_estimate_above_it() {
    let mut runs = vec![("rust", Some(1), Observation::Exact(6 * GIB)); 3];
    runs.extend(vec![
        ("rust", Some(1), Observation::AtLeast(7 * GIB));
        OBSERVED_RUNS - 3
    ]);
    let mut keys = Keys(runs);
    assert!(job_model(&keys, &command("rust"), None).is_some());
    keys.0
        .push(("rust", Some(1), Observation::AtLeast(30 * GIB)));

    assert_eq!(job_model(&keys, &command("rust"), None), None);
    let next = counted_next(&keys, 1);
    assert!(next.is_some_and(|next| next >= 30 * GIB), "{next:?}");
}

fn histories() -> impl proptest::strategy::Strategy<Value = Keys> {
    use proptest::prelude::*;
    let run = (1..16u32, any::<bool>(), 0..32 * GIB).prop_map(|(jobs, whole, peak)| {
        let observation = match whole {
            true => Observation::Exact(peak),
            false => Observation::AtLeast(peak),
        };
        ("rust", Some(jobs), observation)
    });
    proptest::collection::vec(run, 0..60).prop_map(Keys)
}

proptest::proptest! {
    #![proptest_config(shoal_core::test_support::properties::config())]

    /// A run stopped past what the model counted it at never leaves what
    /// admission counts its rerun at below its peak at its jobs.
    #[test]
    fn a_stop_past_the_model_never_leaves_it_below_that_peak(
        mut keys in histories(),
        jobs in 1..16u32,
        over in 1..16 * GIB,
    ) {
        let Some(model) = job_model(&keys, &command("rust"), None) else {
            return Ok(());
        };
        let peak = counted(&model, jobs) + over;
        keys.0.push(("rust", Some(jobs), Observation::AtLeast(peak)));

        let next = counted_next(&keys, jobs);

        proptest::prop_assert!(next.is_none_or(|next| next >= peak), "{next:?} below {peak}");
    }
}

#[test]
fn another_request_s_stop_sets_no_floor() {
    let mut runs = vec![("rust", Some(8), Observation::AtLeast(20 * GIB))];
    runs.extend((0..OBSERVED_RUNS).map(|_| ("rust", Some(1), Observation::Exact(GIB))));
    let keys = Keys(runs);

    let other = job_model(&keys, &command("rust"), Some(&request(1))).unwrap();
    let new = job_model(&keys, &command("rust"), None).unwrap();

    assert_eq!((other.floors.at(8), new.floors.at(8)), (0, 0));
}
