use proptest::prelude::*;
use shoal_protocol::forge::items::{link::LinkKind, reference::ItemRef};

use super::*;

/// A place in run `run`, numbered from 0, which the forge numbers from 1.
fn place(run: u64, leads: bool) -> RunPlace {
    let url = format!("https://forge.example/team/repo/actions/runs/{}", run + 1);
    RunPlace {
        run: ItemRef::parse_kind(LinkKind::Ci, &url).unwrap(),
        leads,
    }
}

#[test]
fn a_run_s_workspace_jobs_take_its_earliest_keys_and_other_runs_keep_theirs() {
    let (container, other, workspace) = (place(1, false), place(2, false), place(1, true));
    let jobs = [(&container, 1), (&other, 2), (&workspace, 3)];
    assert_eq!(lead_within_runs(&jobs), [3, 2, 1]);
}

#[test]
fn only_a_job_that_runs_in_a_shoal_workspace_leads_its_run() {
    let job = |labels: &[&str]| -> QueuedJob {
        serde_json::from_value(serde_json::json!({
            "job": {"handle": "h", "id": 1, "run": 1, "name": "build", "labels": labels},
            "run": {"url": "https://forge.example/team/repo/actions/runs/1", "commit": "abc", "trigger": "other"},
        }))
        .unwrap()
    };
    assert!(RunPlace::of(&job(&["shoal", "linux"])).leads);
    assert!(!RunPlace::of(&job(&["shoal", "docker"])).leads);
    assert!(!RunPlace::of(&job(&["docker"])).leads);
}

proptest! {
    #![proptest_config(shoal_core::test_support::properties::config())]

    /// Each run keeps its keys, and within it every leading job's key comes
    /// before every other job's, each kind in its own order.
    #[test]
    fn each_run_deals_out_its_own_keys_leading_jobs_first(
        jobs in prop::collection::vec((0..3u64, any::<bool>(), 0..20u32), 0..12),
    ) {
        let places: Vec<RunPlace> =
            jobs.iter().map(|&(run, leads, _)| place(run, leads)).collect();
        let keyed: Vec<(&RunPlace, u32)> =
            places.iter().zip(jobs.iter().map(|job| job.2)).collect();
        let dealt = lead_within_runs(&keyed);
        for run in 0..3 {
            let of_run = |keys: &[u32]| {
                let mut kept: Vec<u32> = (jobs.iter().zip(keys))
                    .filter(|(job, _)| job.0 == run)
                    .map(|(_, key)| *key)
                    .collect();
                kept.sort();
                kept
            };
            let given: Vec<u32> = jobs.iter().map(|job| job.2).collect();
            prop_assert_eq!(of_run(&dealt), of_run(&given));
            let dealt_of = |leads: bool| -> Vec<u32> {
                (jobs.iter().zip(&dealt))
                    .filter(|(job, _)| job.0 == run && job.1 == leads)
                    .map(|(_, key)| *key)
                    .collect()
            };
            let (leading, others) = (dealt_of(true), dealt_of(false));
            if let (Some(last), Some(first)) = (leading.iter().max(), others.iter().min()) {
                prop_assert!(last <= first, "{leading:?} before {others:?}");
            }
        }
    }
}
