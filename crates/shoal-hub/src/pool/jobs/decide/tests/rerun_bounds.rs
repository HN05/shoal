use std::collections::BTreeMap;

use proptest::prelude::*;
use shoal_core::test_support::properties::config;

use super::*;

/// A job by its run, its name and the label it asks for.
type JobOf = (u64, &'static str, &'static str);

fn job_of() -> impl Strategy<Value = JobOf> {
    (
        1..4_u64,
        prop_oneof![Just("rust"), Just("docs")],
        prop_oneof![Just("shoal"), Just("docker")],
    )
}

fn listing(jobs: &[JobOf]) -> JobReport {
    let mut listing = report(1, &["shoal"], &[]);
    for (place, (run, name, label)) in jobs.iter().enumerate() {
        let handle = format!("h{place}");
        listing.listed.push(handle.clone());
        listing.jobs.push(ReportedJob {
            job: serde_json::from_value(json!({
                "job": {"handle": handle, "id": 1, "run": run, "name": name, "labels": [label]},
                "run": {"url": format!("https://forge.example/team/repo/actions/runs/{run}"), "workflow": "ci.yml", "commit": "abc", "trigger": "other"},
            }))
            .unwrap(),
            local: None,
        });
    }
    listing
}

fn kept_bound(bounds: &BTreeMap<JobOf, u64>) -> Vec<Bound> {
    (bounds.iter())
        .map(|((run, name, label), bytes)| Bound {
            run: format!("https://forge.example/team/repo/actions/runs/{run}")
                .parse()
                .unwrap(),
            name: (*name).to_owned(),
            labels: labels(&[label]).into(),
            bytes: *bytes,
        })
        .collect()
}

proptest! {
    #![proptest_config(config())]

    #[test]
    fn each_listed_job_takes_only_its_own_jobs_bound_and_only_above_its_own(
        jobs in proptest::collection::vec(job_of(), 0..8),
        bounds in proptest::collection::btree_map(job_of(), 1..100_u64, 0..6),
        own in proptest::collection::vec(proptest::option::of(1..100_u64), 8),
    ) {
        let listing = listing(&jobs);
        let kept = kept_bound(&bounds);
        let own_of = |handle: &str| own[handle[1..].parse::<usize>().unwrap()];

        let bounded = rerun_bounds(&listing, &kept, own_of);

        for (place, job) in jobs.iter().enumerate() {
            let handle = format!("h{place}");
            let expected = (bounds.get(job).copied())
                .filter(|bytes| own[place].is_none_or(|own| own < *bytes));
            let given = (bounded.iter())
                .find(|(bounded, _)| *bounded == handle)
                .map(|(_, bytes)| *bytes);
            prop_assert_eq!(given, expected, "job {} of {:?}", place, job);
        }
        prop_assert!(bounded.len() <= jobs.len());
    }
}
