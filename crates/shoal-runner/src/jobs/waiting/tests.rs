use shoal_forge_types::ci::runner::{JobRun, Trigger};

use super::*;

#[test]
fn only_a_run_on_the_known_default_branch_is_on_it() {
    let run = |trigger| JobRun {
        url: "https://forge.example/team/repo/actions/runs/1"
            .parse()
            .unwrap(),
        workflow: None,
        commit: "abc".into(),
        trigger,
        reference: None,
        fork: false,
    };
    let main = run(Trigger::Branch("main".into()));
    assert!(on_branch(&main, Some("main")));
    assert!(!on_branch(&main, None));
    assert!(!on_branch(
        &run(Trigger::Branch("topic".into())),
        Some("main")
    ));
    assert!(!on_branch(&run(Trigger::Other), Some("main")));
}

#[tokio::test]
async fn waiting_jobs_are_read_every_interval_while_none_could_start() {
    use std::sync::atomic::Ordering;

    use shoal_forge::test_support::Server;

    use crate::{jobs::INTERVAL, stand_in::Fixture};

    let fixture = Fixture::new("[runner]\nenabled = true\n").await;
    let server = Server::start(|_| (404, Vec::new(), b"{}".to_vec()));
    let url = format!("http://{}/team/repo", server.host);
    fixture.place_on_forge(&url);
    fixture.configure(&format!(
        "[machine.forges.\"{}\"]\ntype = \"forgejo\"\nuser_token = \"user\"\n",
        server.host
    ));
    let repository = fixture.repository().clone();
    let registration = crate::jobs::Registration {
        forge_repository: url,
        runner: Some(shoal_forge::ci::runner::RegisteredRunner {
            id: shoal_forge_types::numbers::RunnerId::new(5),
            uuid: "u".to_owned(),
            token: "t".to_owned(),
        }),
    };
    (fixture.runner.store)
        .write(move |tx| crate::jobs::registration::records::keep(tx, &repository, &registration))
        .await
        .unwrap();
    fixture.recorded.could_start.store(false, Ordering::Relaxed);
    let reads = || {
        (server.received().iter())
            .filter(|request| {
                (request.line).starts_with("GET /api/v1/repos/team/repo/actions/runners/jobs?")
            })
            .count()
    };
    let poll = || async {
        let daemon = fixture.daemon();
        fixture.runner.poll_waiting_jobs(&*daemon).await.unwrap();
    };

    // Half the interval leaves no read due, however slow the runner.
    fixture.runner.jobs.age_waiting_read(INTERVAL / 2);
    poll().await;
    assert_eq!(reads(), 0);
    fixture.runner.jobs.age_waiting_read(INTERVAL);
    poll().await;
    assert_eq!(reads(), 1);
}

/// A fixture whose repository's runner is registered on a forge that lists
/// the waiting job `h1` of run 1, a push to `main`, with that forge's
/// server.
async fn polling_fixture() -> (crate::stand_in::Fixture, shoal_forge::test_support::Server) {
    let fixture = crate::stand_in::Fixture::new("[runner]\nenabled = true\n").await;
    serve_jobs(fixture, &["shoal"]).await
}

/// A fixture whose repository's runner is registered on a forge that lists
/// the waiting job `h1` of run 1 on `labels`, a push to `main`, with that
/// forge's server.
async fn serve_jobs(
    fixture: crate::stand_in::Fixture,
    labels: &[&str],
) -> (crate::stand_in::Fixture, shoal_forge::test_support::Server) {
    use serde_json::json;
    use shoal_forge::test_support::Server;

    let labels: Vec<String> = labels.iter().map(|label| (*label).to_owned()).collect();
    let server = Server::start(move |request| {
        let line = request.line.as_str();
        let body = if line.starts_with("GET /api/v1/repos/team/repo/actions/runners/jobs?") {
            json!([{"handle": "h1", "id": 4, "run_id": 1, "name": "rust", "runs_on": labels, "status": "waiting"}])
        } else if line == "GET /api/v1/repos/team/repo/actions/runs/1" {
            json!({
                "id": 1, "index_in_repo": 1, "event": "push", "commit_sha": "abc",
                "workflow_id": "ci.yml", "event_payload": json!({"ref": "refs/heads/main"}).to_string(),
            })
        } else {
            return (404, Vec::new(), b"{}".to_vec());
        };
        (200, Vec::new(), body.to_string().into_bytes())
    });
    let url = format!("http://{}/team/repo", server.host);
    fixture.place_on_forge(&url);
    fixture.configure(&format!(
        "[machine.forges.\"{}\"]\ntype = \"forgejo\"\nuser_token = \"user\"\n",
        server.host
    ));
    let repository = fixture.repository().clone();
    let registration = crate::jobs::Registration {
        forge_repository: url,
        runner: None,
    };
    (fixture.runner.store)
        .write(move |tx| crate::jobs::registration::records::keep(tx, &repository, &registration))
        .await
        .unwrap();
    (fixture, server)
}

/// Set what the fixture's hub answers a report with: no drops, or the
/// error `away` as when it does not answer.
fn hub_answers(fixture: &crate::stand_in::Fixture, answers: bool) {
    let answer = match answers {
        true => Ok(Some(Vec::new())),
        false => Err("away".to_owned()),
    };
    *fixture.recorded.pooled.lock().unwrap() = answer;
}

#[tokio::test]
async fn a_poll_reports_the_handle_of_a_job_it_passed_over() {
    let (fixture, _server) = polling_fixture().await;
    let (records, repository) = (fixture.runner.records.clone(), fixture.repository().clone());
    (fixture.runner.store)
        .write(move |tx| super::super::queue::pass_over(&*records, tx, (&repository, "h1"), None))
        .await
        .unwrap();
    hub_answers(&fixture, true);

    let daemon = fixture.daemon();
    fixture.runner.refresh_waiting_jobs(&*daemon).await.unwrap();
    let reports = fixture.recorded.reports.lock().unwrap();
    assert_eq!(reports[0].listed, ["h1"]);
    assert!(reports[0].jobs.is_empty(), "{:?}", reports[0].jobs);
}

#[tokio::test]
async fn a_poll_the_hub_does_not_answer_queues_the_jobs_reported_before() {
    let (fixture, _server) = polling_fixture().await;
    let daemon = fixture.daemon();
    hub_answers(&fixture, true);
    fixture.runner.refresh_waiting_jobs(&*daemon).await.unwrap();
    assert!(fixture.recorded.queued_jobs.lock().unwrap().is_empty());

    hub_answers(&fixture, false);
    fixture.runner.refresh_waiting_jobs(&*daemon).await.unwrap();
    assert_eq!(*fixture.recorded.queued_jobs.lock().unwrap(), ["h1"]);
}

#[tokio::test]
async fn a_machine_whose_runtime_runs_as_root_leaves_a_workspace_s_containers_to_others() {
    use crate::stand_in::containers::Runtime;
    use shoal_daemon_base::containers::RuntimeMode;
    use shoal_protocol::alerts::AlertKind;

    let runtime = Runtime::default();
    *runtime.mode.lock().unwrap() = RuntimeMode::Rootful;
    let fixture =
        crate::stand_in::Fixture::supplying("[runner]\nenabled = true\n", move |daemon| {
            daemon.job_containers = Box::new(runtime);
        })
        .await;
    let (fixture, _server) = serve_jobs(fixture, &["shoal", "docker"]).await;
    hub_answers(&fixture, false);

    let daemon = fixture.daemon();
    fixture.runner.refresh_waiting_jobs(&*daemon).await.unwrap();
    fixture.runner.refresh_waiting_jobs(&*daemon).await.unwrap();
    assert!(fixture.recorded.queued_jobs.lock().unwrap().is_empty());
    let state = fixture.runner.store.state();
    assert!(passed_over::passed(&state, fixture.repository(), "h1"));
    let alerts = fixture.runner.notifications.list(false, 50).await.unwrap();
    let told: Vec<_> = (alerts.iter())
        .filter(|alert| alert.kind == AlertKind::RunnerFailed)
        .collect();
    assert_eq!(told.len(), 1, "{told:?}");
}
