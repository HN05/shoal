//! Rules a carried lower bound holds for every history of its job's runs.
use proptest::prelude::*;
use shoal_core::test_support::properties::config;

use super::*;
use crate::run_usage::RunHistory;

/// The peaks of a key's whole runs, the earliest first.
fn peaks() -> impl Strategy<Value = Vec<u64>> {
    proptest::collection::vec(1..64 * GIB, 0..12)
}

/// The runs of the job whose whole runs reached `peaks`, then the runs
/// of `stops`, each a stop at its peak.
fn history(peaks: &[u64], stops: &[u64]) -> RunHistory {
    let key = RunKey::ci_job(&job(None));
    let mut history = RunHistory::default();
    let whole = peaks.iter().map(|peak| run(0, *peak));
    for ran in whole.chain(stops.iter().map(|peak| stopped(0, *peak))) {
        history.record(&key, &ran);
    }
    history
}

proptest! {
    #![proptest_config(config())]

    #[test]
    fn a_carried_bound_estimates_as_a_stop_here_at_it_or_at_itself(
        peaks in peaks(),
        bound in 1..96 * GIB,
    ) {
        let carried = job_estimate(&history(&peaks, &[]), &job(Some(bound)));
        let stopped_here = history(&peaks, &[bound]).expected(&RunKey::ci_job(&job(None)), None);
        // Where no runs here make up a margin, the bound alone counts.
        let at_bound = carried.filter(|_| stopped_here.is_none()).map(|estimate| estimate.memory);
        prop_assert!(at_bound.is_none_or(|memory| memory == bound), "{carried:?}");
        prop_assert_eq!(carried.filter(|_| stopped_here.is_some()), stopped_here);
    }

    #[test]
    fn a_bound_no_higher_than_the_jobs_own_floor_counts_as_that_floor(
        peaks in peaks(),
        stop in 1..96 * GIB,
        below in 0..96 * GIB,
    ) {
        let runs = history(&peaks, &[stop]);
        let bound = stop.saturating_sub(below).max(1);
        let carried = job_estimate(&runs, &job(Some(bound)));
        let own = job_estimate(&runs, &job(None));
        // Where no runs here make up a margin, the job counts at its floor.
        let expected = own.or(Some(at_bound(stop)));
        prop_assert_eq!(carried, expected);
    }

    #[test]
    fn a_stop_keeps_at_least_the_bound_the_job_carried(
        peaks in peaks(),
        bound in 1..96 * GIB,
        peak in 1..96 * GIB,
    ) {
        let runs = history(&peaks, &[]);
        let admitted = job_estimate(&runs, &job(Some(bound))).map(|estimate| estimate.memory);
        let stop = Stop { peak, jobs: None, admitted };
        let after = bound_after_stop(&runs, &job(Some(bound)), stop);
        prop_assert!(after.is_some_and(|after| after >= bound), "{after:?} for {bound}");
    }
}
