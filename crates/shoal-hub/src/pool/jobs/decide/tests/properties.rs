//! Rules a report's merge into the pool holds for every report and pool.
use std::collections::{BTreeMap, HashSet};

use proptest::{collection, option, prelude::*, sample};
use shoal_core::test_support::properties::config;
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::hub::pool::{JobReport, LocalJob};

use super::super::{Kept, lists, merge};
use super::{at, desk, kept, labels, report};
use crate::pool::jobs::records::RunLinks;

const HANDLES: [&str; 4] = ["a", "b", "c", "d"];

fn laptop() -> MemberId {
    "laptop".to_owned().into()
}

fn machine() -> impl Strategy<Value = MemberId> {
    prop_oneof![Just(desk()), Just(laptop())]
}

fn handles() -> impl Strategy<Value = Vec<&'static str>> {
    sample::subsequence(HANDLES.to_vec(), 0..=HANDLES.len())
}

fn time() -> impl Strategy<Value = i64> {
    0..60_i64
}

fn run_links() -> impl Strategy<Value = RunLinks> {
    let spaces = sample::subsequence(vec!["x", "y"], 0..=2);
    (time(), spaces).prop_map(|(polled_at, spaces)| RunLinks {
        polled_at: at(polled_at),
        spaces: spaces.into_iter().map(SpaceId::from).collect(),
    })
}

/// The pool's jobs of the report's repository, one per handle it keeps.
fn pool() -> impl Strategy<Value = Vec<Kept>> {
    let job = (
        time(),
        option::of(machine()),
        option::of(time()),
        collection::btree_map(machine(), run_links(), 0..=2),
        any::<bool>(),
    );
    (handles(), collection::vec(job, HANDLES.len())).prop_map(|(handles, jobs)| {
        (handles.into_iter().zip(jobs))
            .map(|(handle, (last_seen, claimer, recorded_at, links, gpu))| {
                let mut job = kept(handle, last_seen);
                job.claimer = claimer;
                job.recorded_at = recorded_at.map(at);
                job.links = links;
                if gpu {
                    job.labels = labels(&["gpu"]);
                }
                job
            })
            .collect()
    })
}

/// A report of `desk` that lists some handles, knows some of them, links
/// some runs, queued some jobs itself and claims some pooled spaces.
fn job_report() -> impl Strategy<Value = JobReport> {
    let job = (
        sample::subsequence(vec!["x", "y"], 0..=2),
        option::of(any::<bool>()),
    );
    (
        handles(),
        handles(),
        option::of(time()),
        time(),
        collection::vec(job, HANDLES.len()),
        sample::subsequence(HANDLES.to_vec(), 0..=HANDLES.len()),
    )
        .prop_map(|(listed, known, after, polled_at, jobs, claimed)| {
            let known: Vec<&str> = known.into_iter().filter(|h| listed.contains(h)).collect();
            let mut report = report(0, &["shoal"], &known);
            report.listed = listed.iter().map(|handle| (*handle).to_owned()).collect();
            report.polled_after = after.map(at);
            report.polled_at = at(polled_at);
            for (reported, (spaces, local)) in report.jobs.iter_mut().zip(jobs) {
                reported.job.space_ids = spaces.into_iter().map(SpaceId::from).collect();
                reported.local = local.map(|admitted| LocalJob {
                    space: SpaceId::from(format!("space-{}", reported.job.job.handle)),
                    number: 9.into(),
                    admitted,
                });
            }
            report.claimed = (claimed.into_iter())
                .map(|handle| SpaceId::from(format!("space-{handle}")))
                .collect();
            report
        })
}

/// The pool and the handles of the jobs it removed lately, which it keeps
/// no more.
fn pool_and_gone() -> impl Strategy<Value = (Vec<Kept>, HashSet<String>)> {
    (pool(), handles()).prop_map(|(pool, gone)| {
        let gone = (gone.into_iter())
            .filter(|handle| pool.iter().all(|job| job.handle != *handle))
            .map(str::to_owned)
            .collect();
        (pool, gone)
    })
}

/// The spaces `report` holds, as its machine's jobs or claims.
fn held(report: &JobReport) -> HashSet<SpaceId> {
    (report.jobs.iter())
        .filter_map(|reported| reported.local.as_ref())
        .map(|local| local.space.clone())
        .chain(report.claimed.iter().cloned())
        .collect()
}

fn find<'a>(pool: &'a [Kept], space: &SpaceId) -> &'a Kept {
    pool.iter().find(|job| &job.space == space).unwrap()
}

proptest! {
    #![proptest_config(config())]

    /// A report releases only a grant the pool recorded as its machine's
    /// before it polled, of a job it lists or could not list, and never one
    /// it holds as a job or a claim.
    #[test]
    fn a_report_releases_no_grant_it_holds_or_heard_of_too_late(
        (pool, gone) in pool_and_gone(),
        report in job_report(),
    ) {
        let merged = merge((&desk(), &report), &pool, &gone);
        let held = held(&report);
        for space in &merged.released {
            let job = find(&pool, space);
            prop_assert!(!held.contains(space), "{merged:?}");
            let could_list = lists(&report.labels, &job.labels);
            prop_assert!(report.listed.contains(&job.handle) || !could_list);
            prop_assert_eq!(job.claimer.as_ref(), Some(&desk()));
            let recorded = job.recorded_at.unwrap();
            prop_assert!(report.polled_after.is_some_and(|after| after > recorded));
        }
    }

    /// A report removes only a job it could list but leaves out, which the
    /// pool last saw before its machine heard from the hub, and never one
    /// it sees.
    #[test]
    fn a_report_removes_only_jobs_sighted_before_its_poll(
        (pool, gone) in pool_and_gone(),
        report in job_report(),
    ) {
        let merged = merge((&desk(), &report), &pool, &gone);
        for space in &merged.removed {
            let job = find(&pool, space);
            prop_assert!(!report.listed.contains(&job.handle));
            prop_assert!(report.polled_after.is_some_and(|after| after > job.last_seen));
            prop_assert!(!merged.seen.contains(space));
        }
    }

    /// A report changes only its own machine's run links, and only when it
    /// polled after the report that set them.
    #[test]
    fn a_report_changes_only_its_machines_newer_run_links(
        (pool, gone) in pool_and_gone(),
        report in job_report(),
    ) {
        let merged = merge((&desk(), &report), &pool, &gone);
        for linked in &merged.linked {
            let job = find(&pool, &linked.space);
            let others = |links: &BTreeMap<MemberId, RunLinks>| {
                let mut links = links.clone();
                links.remove(&desk());
                links
            };
            prop_assert_eq!(others(&linked.links), others(&job.links));
            let earlier = job.links.get(&desk());
            prop_assert!(earlier.is_none_or(|links| links.polled_at < report.polled_at));
            prop_assert_eq!(linked.links[&desk()].polled_at, report.polled_at);
        }
    }

    /// A report adds no job the pool keeps or removed lately, except one
    /// its machine's own copy replaces.
    #[test]
    fn a_report_adds_no_kept_or_removed_job_but_a_replaced_one(
        (pool, gone) in pool_and_gone(),
        report in job_report(),
    ) {
        let merged = merge((&desk(), &report), &pool, &gone);
        for handle in &merged.added {
            prop_assert!(!gone.contains(handle), "{merged:?}");
            let kept = pool.iter().find(|job| &job.handle == handle);
            prop_assert!(kept.is_none_or(|job| merged.replaced.contains(&job.space)));
        }
    }
}
