use serde_json::json;
use shoal_protocol::hub::{
    directory::RepositoryOrigin,
    pool::{JobReport, LocalJob, ReportedJob},
};

use super::*;

fn at(seconds: i64) -> UnixTime {
    UnixTime::from_seconds(seconds)
}

fn labels(labels: &[&str]) -> Vec<String> {
    labels.iter().map(|label| (*label).to_owned()).collect()
}

/// A report polled at `polled_at` with the labels `polled`, listing a job
/// for each of `handles`, each on the label `shoal`.
fn report(polled_at: i64, polled: &[&str], handles: &[&str]) -> JobReport {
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
        polled_at: at(polled_at),
        listed_at: at(polled_at),
        sent_at: at(polled_at),
        labels: labels(polled),
        listed: handles.iter().map(|handle| (*handle).to_owned()).collect(),
        jobs,
        claimed: Vec::new(),
    }
}

fn kept(handle: &str, last_seen: i64) -> Kept {
    Kept {
        space: SpaceId::from(format!("space-{handle}")),
        handle: handle.to_owned(),
        labels: labels(&["shoal"]),
        last_seen: at(last_seen),
        claimer: None,
        recorded_at: None,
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
fn a_report_polled_just_after_a_sighting_removes_nothing() {
    // Its machine's first report may count its delivery into its clock's
    // offset, which dates it later than it polled.
    let pool = [kept("taken", 5)];
    let merge = merge(&report(30, &["shoal"], &[]), &pool, &HashSet::new());
    assert!(merge.removed.is_empty(), "{merge:?}");
}

#[test]
fn a_stale_report_removes_nothing_and_sees_nothing() {
    let pool = [kept("listed", 20), kept("unlisted", 20)];
    let merge = merge(&report(10, &["shoal"], &["listed"]), &pool, &HashSet::new());
    assert_eq!(merge, Merge::default());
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

/// A report of the job `pr` whose run `desk` links to `spaces`.
fn linking(spaces: &[&str]) -> JobReport {
    let mut report = report(10, &["shoal"], &["pr"]);
    report.jobs[0].job.space_ids = spaces.iter().map(|space| (*space).into()).collect();
    report
}

#[test]
fn a_report_replaces_its_machines_run_links_and_keeps_the_others() {
    let laptop: MemberId = "laptop".to_owned().into();
    let mut pooled = kept("pr", 5);
    pooled.links = BTreeMap::from([(laptop.clone(), vec!["there".into()])]);
    let linked = merge(&linking(&["here"]), &[pooled.clone()], &HashSet::new()).linked;
    assert_eq!(
        linked[0].spaces,
        [SpaceId::from("here"), SpaceId::from("there")]
    );

    pooled.links = linked[0].links.clone();
    let same = merge(&linking(&["here"]), &[pooled.clone()], &HashSet::new());
    assert!(same.linked.is_empty(), "{same:?}");

    let unlinked = merge(&linking(&[]), &[pooled], &HashSet::new()).linked;
    assert_eq!(unlinked[0].spaces, [SpaceId::from("there")]);
    assert_eq!(
        unlinked[0].links,
        BTreeMap::from([(laptop, vec!["there".into()])])
    );
}

#[test]
fn a_report_releases_a_recorded_grant_it_holds_neither_as_a_job_nor_a_claim() {
    let mut granted = kept("lost", 5);
    granted.claimer = Some(desk());
    granted.recorded_at = Some(at(5));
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
fn a_report_polled_before_a_grant_was_recorded_leaves_it() {
    // A report a timeout left in flight read its machine's claims before
    // the machine claimed the job and confirmed it.
    let mut granted = kept("claimed-since", 5);
    granted.claimer = Some(desk());
    granted.recorded_at = Some(at(20));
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
fn a_poll_time_moves_onto_the_hubs_clock() {
    // A machine whose clock runs 100 seconds ahead polled at its 1_090.
    assert_eq!(hub_poll_time(at(1_090), -100, at(1_000)), at(990));
    // One 50 seconds behind polled at its 945.
    assert_eq!(hub_poll_time(at(945), 50, at(1_000)), at(995));
    // Never later than the hub's now.
    assert_eq!(hub_poll_time(at(1_200), -100, at(1_000)), at(1_000));
}

#[test]
fn a_late_report_does_not_move_a_machines_clock_offset() {
    // Sent at the machine's 900 and read at the hub's 1_000: 100 behind.
    let offset = clock_offset(None, at(900), at(1_000));
    assert_eq!(offset, 100);
    // A report delayed 30 seconds on its way shows a longer gap.
    assert_eq!(clock_offset(Some(offset), at(1_000), at(1_130)), 100);
    // A shorter gap, as the clock was set forward, takes its place.
    assert_eq!(clock_offset(Some(offset), at(1_050), at(1_140)), 90);
}

#[test]
fn a_job_listed_without_its_run_confirms_none_of_its_machines_links() {
    let laptop: MemberId = "laptop".to_owned().into();
    let mut pooled = kept("pr", 5);
    pooled.links = BTreeMap::from([
        (desk(), vec!["here".into()]),
        (laptop.clone(), vec!["there".into()]),
    ]);
    let mut passed_over = report(10, &["shoal"], &[]);
    passed_over.listed = vec!["pr".to_owned()];
    let linked = merge(&passed_over, &[pooled], &HashSet::new()).linked;
    assert_eq!(
        linked[0].links,
        BTreeMap::from([(laptop, vec!["there".into()])])
    );
}

#[test]
fn a_report_sees_its_jobs_when_its_read_ended() {
    // Its read began before the job's last sighting and ended after it.
    let mut slow = report(40, &["shoal"], &["listed"]);
    slow.listed_at = at(60);
    let merge = merge(&slow, &[kept("listed", 50)], &HashSet::new());
    assert_eq!(merge.seen, spaces(&["listed"]));
}
