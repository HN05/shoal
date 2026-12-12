use serde_json::json;
use shoal_protocol::hub::{
    directory::RepositoryOrigin,
    pool::{HeardRevision, JobReport, LocalJob, ReportedJob},
};
use shoal_protocol::model::RunnerLabels;

use super::*;
use crate::pool::jobs::records::RunLinks;

fn at(seconds: i64) -> UnixTime {
    UnixTime::from_seconds(seconds)
}

fn rev(revision: u64) -> Revision {
    Revision::new(revision)
}

fn labels(labels: &[&str]) -> Vec<String> {
    labels.iter().map(|label| (*label).to_owned()).collect()
}

/// A report polled after its machine heard of the pool's revision `after`,
/// with the labels `polled`, listing a job
/// for each of `handles`, each on the label `shoal`.
fn report(after: u64, polled: &[&str], handles: &[&str]) -> JobReport {
    let jobs = (handles.iter())
        .map(|handle| ReportedJob {
            job: serde_json::from_value(json!({
                "job": {"handle": handle, "id": 1, "run": 1, "name": "rust", "labels": ["shoal"]},
                "run": {"url": "https://forge.example/team/repo/actions/runs/1", "workflow": "ci.yml", "commit": "abc", "trigger": "other"},
            }))
            .unwrap(),
            local: None,
        })
        .collect();
    JobReport {
        repository: RepositoryOrigin {
            origin: Some("forge.example/team/repo".into()),
            url: None,
            name: "repo".into(),
        },
        polled_after: Some(rev(after)),
        labels: RunnerLabels {
            names: labels(polled),
            workspace_containers: false,
        },
        listed: handles.iter().map(|handle| (*handle).to_owned()).collect(),
        jobs,
        claimed: Vec::new(),
    }
}

fn kept(handle: &str, seen_in: u64) -> Kept {
    Kept {
        space: SpaceId::from(format!("space-{handle}")),
        handle: handle.to_owned(),
        labels: labels(&["shoal"]),
        seen_in: rev(seen_in),
        claimer: None,
        recorded_in: None,
        links: BTreeMap::new(),
    }
}

fn desk() -> MemberId {
    "desk".to_owned().into()
}

/// What `report` changes, as the machine `desk` sends it.
fn merge(report: &JobReport, kept: &[Kept], gone: &HashSet<String>) -> Merge {
    super::merge((&desk(), report), kept, gone)
}

/// `report` with the job of `handle` queued on the reporting machine in the
/// space `space`, `admitted` there or waiting.
fn queued_here(mut report: JobReport, handle: &str, space: &str, admitted: bool) -> JobReport {
    let job = (report.jobs.iter_mut()).find(|reported| reported.job.job.handle == handle);
    job.unwrap().local = Some(LocalJob {
        space: space.into(),
        number: 9.into(),
        admitted,
    });
    report
}

fn spaces(handles: &[&str]) -> Vec<SpaceId> {
    (handles.iter())
        .map(|handle| SpaceId::from(format!("space-{handle}")))
        .collect()
}

#[test]
fn a_report_adds_the_jobs_the_pool_neither_keeps_nor_removed_lately() {
    let gone = HashSet::from(["removed".to_owned()]);
    let merge = merge(
        &report(10, &["shoal"], &["new", "kept", "removed"]),
        &[kept("kept", 5)],
        &gone,
    );
    assert_eq!(merge.added, ["new"]);
    assert_eq!(merge.seen, spaces(&["kept"]));
}

#[test]
fn a_report_sees_a_job_it_lists_but_knows_nothing_more_of() {
    let mut report = report(10, &["shoal"], &[]);
    report.listed = vec!["passed-over".to_owned()];
    let merge = merge(&report, &[kept("passed-over", 5)], &HashSet::new());
    assert_eq!(merge.seen, spaces(&["passed-over"]));
    assert!(merge.removed.is_empty(), "{merge:?}");
}

#[test]
fn a_report_removes_a_job_it_leaves_out_once_polled_after_its_last_sighting() {
    let pool = [kept("taken", 5), kept("listed", 5)];
    let merge = merge(&report(40, &["shoal"], &["listed"]), &pool, &HashSet::new());
    assert_eq!(merge.removed, spaces(&["taken"]));
}

#[test]
fn a_report_whose_machine_heard_of_no_later_merge_removes_nothing() {
    // However late it arrives, its poll may have begun before the merge
    // that last saw the job.
    let pool = [kept("taken", 20)];
    let stale = merge(&report(20, &["shoal"], &[]), &pool, &HashSet::new());
    assert!(stale.removed.is_empty(), "{stale:?}");
    let mut unheard = report(40, &["shoal"], &[]);
    unheard.polled_after = None;
    let first = merge(&unheard, &pool, &HashSet::new());
    assert!(first.removed.is_empty(), "{first:?}");
}

#[test]
fn a_stale_report_still_sees_what_it_lists() {
    let pool = [kept("listed", 20), kept("unlisted", 20)];
    let merge = merge(&report(10, &["shoal"], &["listed"]), &pool, &HashSet::new());
    assert_eq!(merge.seen, spaces(&["listed"]));
    assert!(merge.removed.is_empty(), "{merge:?}");
}

#[test]
fn a_report_that_could_not_list_a_job_leaves_it() {
    let mut other = kept("other-labels", 5);
    other.labels = labels(&["gpu"]);
    let merge = merge(&report(40, &["shoal"], &[]), &[other], &HashSet::new());
    assert!(merge.removed.is_empty(), "{merge:?}");
}

#[test]
fn a_poll_lists_the_jobs_whose_labels_it_asked_for_all_of_them() {
    let polled = labels(&["shoal", "shoal-linux-x64"]);
    assert!(lists(&polled, &labels(&["shoal"])));
    assert!(!lists(&polled, &labels(&["shoal", "gpu"])));
}

#[test]
fn the_pool_remembers_a_removed_job_for_a_while() {
    let removed = at(1_000);
    let remembered_for = i64::try_from(REMEMBERED.as_secs()).unwrap();
    assert!(remembered(removed, at(1_000 + remembered_for - 1)));
    assert!(!remembered(removed, at(1_000 + remembered_for)));
}

#[test]
fn the_pool_adds_a_job_its_machine_queued_there_as_its_claim() {
    let report = queued_here(report(10, &["shoal"], &["new"]), "new", "here", false);
    let merge = merge(&report, &[], &HashSet::new());
    assert_eq!(merge.added, ["new"]);
    assert!(merge.dropped.is_empty(), "{merge:?}");
}

#[test]
fn a_machine_keeps_a_job_it_admitted_or_claimed_in_the_same_space() {
    let admitted = queued_here(
        report(10, &["shoal"], &["started"]),
        "started",
        "here",
        true,
    );
    assert!(merge(&admitted, &[], &HashSet::new()).dropped.is_empty());

    let mut claimed = kept("claimed", 5);
    claimed.claimer = Some(desk());
    let space = claimed.space.to_string();
    let report = queued_here(
        report(10, &["shoal"], &["claimed"]),
        "claimed",
        &space,
        false,
    );
    assert!(
        merge(&report, &[claimed], &HashSet::new())
            .dropped
            .is_empty()
    );
}

#[test]
fn a_machines_own_copy_replaces_a_pooled_job_no_machine_claims() {
    let report = queued_here(report(10, &["shoal"], &["pooled"]), "pooled", "here", false);
    let merge = merge(&report, &[kept("pooled", 5)], &HashSet::new());
    assert_eq!(merge.replaced, spaces(&["pooled"]));
    assert_eq!(merge.added, ["pooled"]);
    assert!(merge.dropped.is_empty(), "{merge:?}");
}

#[test]
fn a_machine_drops_its_copy_of_a_job_another_claims_or_the_pool_removed() {
    let mut claimed = kept("claimed", 5);
    claimed.claimer = Some("laptop".to_owned().into());
    let claims = queued_here(
        report(10, &["shoal"], &["claimed"]),
        "claimed",
        "here",
        false,
    );
    let taken = merge(&claims, &[claimed], &HashSet::new());
    assert_eq!(taken.dropped, [SpaceId::from("here")]);
    assert!(taken.replaced.is_empty(), "{taken:?}");

    let gone = HashSet::from(["removed".to_owned()]);
    let lists = queued_here(
        report(10, &["shoal"], &["removed"]),
        "removed",
        "here",
        false,
    );
    let removed = merge(&lists, &[], &gone);
    assert_eq!(removed.dropped, [SpaceId::from("here")]);
    assert!(removed.added.is_empty(), "{removed:?}");
}

/// A report of the job `pr`, polled after `after`, whose run `desk` links
/// to `spaces`.
fn linking(after: u64, spaces: &[&str]) -> JobReport {
    let mut report = report(after, &["shoal"], &["pr"]);
    report.jobs[0].job.space_ids = spaces.iter().map(|space| (*space).into()).collect();
    report
}

/// The links of a run a report polled after `after` gave to `spaces`.
fn links(after: u64, spaces: &[&str]) -> RunLinks {
    RunLinks {
        polled_after: Some(rev(after)),
        spaces: spaces.iter().map(|space| (*space).into()).collect(),
    }
}

#[test]
fn a_report_replaces_its_machines_run_links_and_keeps_the_others() {
    let laptop: MemberId = "laptop".to_owned().into();
    let mut pooled = kept("pr", 5);
    pooled.links = BTreeMap::from([(laptop.clone(), links(5, &["there"]))]);
    let linked = merge(&linking(10, &["here"]), &[pooled.clone()], &HashSet::new()).linked;
    let both = [SpaceId::from("here"), SpaceId::from("there")];
    assert_eq!(linked[0].spaces.as_deref(), Some(&both[..]));

    pooled.links = linked[0].links.clone();
    let same = merge(&linking(20, &["here"]), &[pooled.clone()], &HashSet::new()).linked;
    assert_eq!(same[0].spaces, None, "the run is for the same spaces");

    let unlinked = merge(&linking(20, &[]), &[pooled], &HashSet::new()).linked;
    let there = [SpaceId::from("there")];
    assert_eq!(unlinked[0].spaces.as_deref(), Some(&there[..]));
    assert_eq!(
        unlinked[0].links,
        BTreeMap::from([(desk(), links(20, &[])), (laptop, links(5, &["there"]))])
    );
}

#[test]
fn an_older_report_of_a_machine_changes_none_of_its_run_links() {
    // Desk's report polled after revision 20 unlinked the run before its
    // report polled after revision 10 arrived.
    let mut pooled = kept("pr", 5);
    pooled.links = BTreeMap::from([(desk(), links(20, &[]))]);
    let older = merge(&linking(10, &["here"]), &[pooled], &HashSet::new());
    assert!(older.linked.is_empty(), "{older:?}");
}

#[test]
fn a_report_releases_a_recorded_grant_it_holds_neither_as_a_job_nor_a_claim() {
    let mut granted = kept("lost", 5);
    granted.claimer = Some(desk());
    granted.recorded_in = Some(rev(5));
    let lost = merge(
        &report(40, &["shoal"], &["lost"]),
        &[granted.clone()],
        &HashSet::new(),
    );
    assert_eq!(lost.released, spaces(&["lost"]));

    let mut claims = report(40, &["shoal"], &["lost"]);
    claims.claimed = spaces(&["lost"]);
    let claimed = merge(&claims, &[granted.clone()], &HashSet::new());
    assert!(claimed.released.is_empty(), "{claimed:?}");

    let space = granted.space.to_string();
    let queued = queued_here(report(40, &["shoal"], &["lost"]), "lost", &space, false);
    let held = merge(&queued, &[granted], &HashSet::new());
    assert!(held.released.is_empty(), "{held:?}");
}

#[test]
fn a_report_releases_a_lost_grant_its_poll_could_not_list() {
    // The machine's runner labels changed since the hub granted it the job,
    // so its poll no longer lists it, and its copy went with that poll.
    let mut granted = kept("relabelled", 5);
    granted.claimer = Some(desk());
    granted.recorded_in = Some(rev(5));
    granted.labels = labels(&["gpu"]);
    let relabelled = merge(&report(40, &["shoal"], &[]), &[granted], &HashSet::new());
    assert_eq!(relabelled.released, spaces(&["relabelled"]));
}

#[test]
fn a_report_polled_before_a_grant_was_recorded_leaves_it() {
    // A report a timeout left in flight read its machine's claims before
    // the machine claimed the job and confirmed it, which the hub recorded
    // no earlier than the latest time the machine had heard from it.
    let mut granted = kept("claimed-since", 5);
    granted.claimer = Some(desk());
    granted.recorded_in = Some(rev(40));
    let older = merge(
        &report(40, &["shoal"], &["claimed-since"]),
        &[granted],
        &HashSet::new(),
    );
    assert!(older.released.is_empty(), "{older:?}");
}

#[test]
fn an_admitted_copy_replaces_a_row_no_machine_claims_and_is_never_dropped() {
    let admitted = queued_here(report(10, &["shoal"], &["pooled"]), "pooled", "here", true);
    let replaces = merge(&admitted, &[kept("pooled", 5)], &HashSet::new());
    assert_eq!(replaces.replaced, spaces(&["pooled"]));
    assert_eq!(replaces.added, ["pooled"]);

    let mut claimed = kept("pooled", 5);
    claimed.claimer = Some("laptop".to_owned().into());
    let runs = merge(&admitted, &[claimed], &HashSet::new());
    assert!(runs.dropped.is_empty(), "{runs:?}");
}

#[test]
fn a_machine_keeps_the_latest_revision_it_heard_as_one_member() {
    let laptop: MemberId = "laptop".to_owned().into();
    let first = heard_as(None, &desk(), rev(5));
    let later = heard_as(Some(first.clone()), &desk(), rev(9));
    assert_eq!(later.revision, rev(9));
    let late_reply = heard_as(Some(later.clone()), &desk(), rev(7));
    assert_eq!(late_reply.revision, rev(9));
    // Joined to another hub as another member, the machine counts that
    // hub's revisions alone.
    let other_hub = heard_as(Some(later), &laptop, rev(2));
    assert_eq!(
        other_hub,
        HeardRevision {
            machine: laptop,
            revision: rev(2)
        }
    );
}

#[test]
fn a_report_polls_after_no_revision_its_machine_heard_as_another_member() {
    let laptop: MemberId = "laptop".to_owned().into();
    let heard = HeardRevision {
        machine: desk(),
        revision: rev(1000),
    };
    assert_eq!(
        revision_heard_as(Some(heard.clone()), &desk()),
        Some(rev(1000))
    );
    assert_eq!(revision_heard_as(Some(heard), &laptop), None);
}

#[test]
fn a_job_listed_without_its_run_confirms_none_of_its_machines_links() {
    let laptop: MemberId = "laptop".to_owned().into();
    let mut pooled = kept("pr", 5);
    pooled.links = BTreeMap::from([
        (desk(), links(5, &["here"])),
        (laptop.clone(), links(5, &["there"])),
    ]);
    let mut passed_over = report(10, &["shoal"], &[]);
    passed_over.listed = vec!["pr".to_owned()];
    let linked = merge(&passed_over, &[pooled], &HashSet::new()).linked;
    assert_eq!(
        linked[0].links,
        BTreeMap::from([(desk(), links(10, &[])), (laptop, links(5, &["there"]))])
    );
}

mod properties;

/// The lower bound a stop of the job `name` of run 1 set at `bytes`.
fn bound(name: &str, bytes: u64) -> Bound {
    Bound {
        run: "https://forge.example/team/repo/actions/runs/1"
            .parse()
            .unwrap(),
        name: name.to_owned(),
        bytes,
    }
}

#[test]
fn a_listed_job_of_a_stopped_jobs_run_and_name_takes_its_bound() {
    let report = report(1, &["shoal"], &["h1"]);
    let bounds = [bound("docs", 4), bound("rust", 12)];

    let bounded = rerun_bounds(&report, &bounds, |_| None);

    assert_eq!(bounded, [("h1", 12)]);
}

#[test]
fn a_pooled_job_takes_only_a_bound_above_its_own() {
    let report = report(1, &["shoal"], &["h1"]);
    let bounds = [bound("rust", 12)];

    assert_eq!(rerun_bounds(&report, &bounds, |_| Some(12)), []);
    assert_eq!(rerun_bounds(&report, &bounds, |_| Some(8)), [("h1", 12)]);
}

mod rerun_bounds;
