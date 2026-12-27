use std::path::Path;

use shoal_forge_types::ci::runner::{Trigger, WaitingJob};
use shoal_forge_types::items::reference::ItemRef;
use shoal_forge_types::numbers::{JobId, RunId};
use shoal_protocol::{
    model::{LinkedItem, Space},
    repository::OriginKey,
    test_support,
};

use super::*;
use crate::{
    jobs::reruns::tests::{another, claimed, taken},
    stand_in::Fixture,
};

const REPOSITORY: &str = "https://forge.example/team/repo";

fn item(path: &str) -> ItemRef {
    format!("{REPOSITORY}/{path}").parse().unwrap()
}

fn space(id: &str, branch: &str, run: Option<ItemRef>) -> Space {
    let workspace = test_support::workspace(id, "repo", branch, Path::new("/work"));
    let mut space = test_support::space(&workspace);
    space.links.related = (run.into_iter())
        .map(|url| LinkedItem { url, title: None })
        .collect();
    space
}

fn reran(source: Option<JobSource>) -> RerunJob {
    RerunJob {
        run: item("actions/runs/7"),
        name: "rust".into(),
        source,
        cut_off_by: "the machine going to sleep".into(),
        machine: "laptop".into(),
    }
}

async fn following() -> Fixture {
    let fixture = Fixture::new("").await;
    fixture.place_on_forge(REPOSITORY);
    *fixture.recorded.spaces.lock().unwrap() = vec![
        space("owner", "fix-login", None),
        space("watcher", "docs", Some(item("actions/runs/7"))),
        space("unrelated", "fix-ui", Some(item("actions/runs/8"))),
    ];
    fixture
}

#[tokio::test]
async fn a_rerun_reaches_the_spaces_that_follow_its_run_or_own_its_branch() {
    let fixture = following().await;
    let source = JobSource {
        origin: OriginKey::of(REPOSITORY),
        trigger: Trigger::Branch("fix-login".into()),
    };
    let job = reran(Some(source));
    (fixture.runner.report_rerun(&*fixture.daemon, &job))
        .await
        .unwrap();
    let told = fixture.recorded.reruns.lock().unwrap().clone();
    let run = item("actions/runs/7").to_string();
    assert_eq!(
        told,
        [
            ("owner".into(), "fix-login".to_owned()),
            ("watcher".into(), run)
        ]
    );
}

#[tokio::test]
async fn a_rerun_that_names_no_source_reaches_the_spaces_that_link_its_run() {
    let fixture = following().await;
    (fixture.runner.report_rerun(&*fixture.daemon, &reran(None)))
        .await
        .unwrap();
    let told = fixture.recorded.reruns.lock().unwrap().clone();
    let run = item("actions/runs/7").to_string();
    assert_eq!(told, [("watcher".into(), run)]);
}

#[tokio::test]
async fn a_job_cut_off_tells_the_machine_which_job_stopped_and_why() {
    let fixture = Fixture::new("").await;
    let taken = TakenJob {
        run: item("actions/runs/7"),
        job: WaitingJob {
            handle: "h".into(),
            id: JobId::new(3),
            run: RunId::new(7),
            name: "rust".into(),
            labels: vec!["shoal".into()].into(),
        },
    };
    (fixture.runner)
        .tell_cut_off(&*fixture.daemon, &taken, &JobStop::Sleep)
        .await;
    let alerts = fixture.runner.notifications.list(false, 10).await.unwrap();
    let [alert] = &alerts[..] else {
        panic!("{alerts:?}");
    };
    assert_eq!(alert.kind, AlertKind::JobCutOff);
    let said = [
        "rust",
        &item("actions/runs/7").to_string(),
        &JobStop::Sleep.to_string(),
    ];
    assert!(
        said.iter().all(|part| alert.message.contains(part)),
        "{}",
        alert.message
    );
}

#[tokio::test]
async fn any_job_of_the_claimed_run_has_the_source_of_that_run() {
    let fixture = following().await;
    let source = async |taken: TakenJob| {
        (fixture.runner)
            .source_of(&*fixture.daemon, &claimed(None), &taken)
            .await
    };
    let expected = Some(JobSource {
        origin: OriginKey::of(REPOSITORY),
        trigger: Trigger::Other,
    });
    assert_eq!(source(taken()).await, expected);
    let relabelled = another(|job| job.labels = vec!["docker".into()].into());
    assert_eq!(source(relabelled).await, expected);
    let renamed = another(|job| job.name = "docs".into());
    assert_eq!(source(renamed).await, expected);
    let of_another_run = another(|job| job.run = RunId::new(8));
    assert_eq!(source(of_another_run).await, None);
}

#[tokio::test]
async fn a_rerun_here_reaches_the_spaces_here_and_the_hub() {
    let fixture = following().await;
    let job = reran(None);
    (fixture.runner.tell_reran(&*fixture.daemon, &job)).await;
    assert_eq!(fixture.recorded.reruns.lock().unwrap().len(), 1);
    assert_eq!(*fixture.recorded.told_reruns.lock().unwrap(), [job]);
}

#[tokio::test(start_paused = true)]
async fn a_hub_that_does_not_answer_holds_a_rerun_up_no_longer_than_its_limit() {
    let fixture = Fixture::new("").await;
    (fixture.recorded.hub_hangs).store(true, std::sync::atomic::Ordering::SeqCst);
    let started = tokio::time::Instant::now();
    (fixture.runner.tell_reran(&*fixture.daemon, &reran(None))).await;
    assert_eq!(started.elapsed(), TELL_LIMIT);
}
