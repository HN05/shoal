use super::*;
use crate::{sessions::HostName, terminal::place_plan::PlacePlan};
use shoal_ids::space_ids::SpaceId;

fn place() -> Origin {
    Origin::created(HostName::Tmux, "shoal:1".to_owned())
}

#[tokio::test(start_paused = true)]
async fn a_place_that_runs_its_worker_reports_it() {
    let ran = Ran::create().unwrap();
    let plan = PlacePlan {
        ran: Some(ran.path().to_owned()),
        ..PlacePlan::new(&SpaceId::from("space".to_owned()), None)
    };
    plan.report_running();
    ran.wait(&place()).await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn a_place_that_never_runs_its_worker_fails_the_launch() {
    let ran = Ran::create().unwrap();
    let file = ran.path().to_owned();
    let error = ran.wait(&place()).await.unwrap_err();
    assert!(format!("{error:#}").contains("never ran"), "{error:#}");
    assert!(!file.exists(), "{}", file.display());
}
