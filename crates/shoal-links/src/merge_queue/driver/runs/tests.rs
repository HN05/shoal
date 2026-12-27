use shoal_forge_types::{
    ForgeRepo,
    ci::{JobState, checks::CommitCheck, run_action::Run},
    numbers::{RunId, RunNumber},
};

use super::QueueRuns;

fn forge() -> ForgeRepo {
    ForgeRepo::parse("https://codeberg.org/team/repo").unwrap()
}

fn run_url(number: u64) -> String {
    format!("https://codeberg.org/team/repo/actions/runs/{number}")
}

fn run(number: u64) -> Run {
    Run {
        id: RunId::new(1000 + number),
        url: run_url(number),
        branch: Some("shoal/queue/main".into()),
        workflow: Some("ci.yml".into()),
        commit: None,
        pull: None,
        state: JobState::Running,
        result: None,
        waiting: false,
        pull_head: None,
        finish: None,
        fork: false,
    }
}

fn check(name: &str, target: String) -> CommitCheck {
    CommitCheck {
        name: name.to_owned(),
        state: JobState::Cancelled,
        target,
    }
}

#[test]
fn the_newest_run_goes_by_the_number_its_checks_link() {
    let runs = QueueRuns::new(&forge(), vec![run(7), run(9), run(8)]).unwrap();
    assert_eq!(runs.newest(), Some(RunNumber::new(9)));
    assert_eq!(QueueRuns::default().newest(), None);
}

#[test]
fn a_heads_own_checks_leave_out_those_of_the_queue_branchs_runs() {
    let runs = QueueRuns::new(&forge(), vec![run(7)]).unwrap();
    let own = check("ci / test (pull_request)", format!("{}/jobs/0", run_url(6)));
    let elsewhere = check("deploy", "https://ci.example/7".to_owned());
    let queue = check("ci / test (push)", format!("{}/jobs/0", run_url(7)));
    let checks = vec![own.clone(), queue, elsewhere.clone()];
    assert_eq!(
        runs.without_queue_checks(&forge(), checks),
        [own, elsewhere]
    );
}
