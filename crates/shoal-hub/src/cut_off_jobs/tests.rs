use std::sync::{Arc, Mutex};

use serde_json::json;
use shoal_core::test_support::stalls::guard;

use super::*;
use crate::{packages::tests::hub, stand_in::StandIn, test_support};

fn cut_off(stopped_at: UnixTime) -> CutOffJob {
    serde_json::from_value(json!({
        "run": "https://forge.example/team/repo/actions/runs/7",
        "job": 12,
        "handle": "first",
        "name": "rust",
        "cut_off_by": "the machine going to sleep",
        "stopped_at": stopped_at,
        "source": {
            "origin": "forge.example/team/repo",
            "trigger": {"branch": "fix-login"},
        },
    }))
    .unwrap()
}

async fn held(hub: &Hub) -> Vec<String> {
    let held = held_jobs(&hub.store.state());
    held.into_iter().map(|held| held.job.name).collect()
}

async fn alerts(hub: &Hub, kind: AlertKind) -> Vec<String> {
    let alerts = hub.notifications.list(false, 50).await.unwrap();
    (alerts.into_iter())
        .filter(|alert| alert.kind == kind)
        .map(|alert| alert.message)
        .collect()
}

#[tokio::test]
async fn a_handed_job_reruns_once_its_run_finishes_and_the_user_hears_of_it() {
    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root, "", &["laptop"]).await;
    let laptop = MemberId::from("laptop".to_owned());
    let now = UnixTime::now();
    hub.hear_cut_off(&laptop, vec![cut_off(now)]).await.unwrap();
    let daemon = StandIn::default();
    daemon.rerun_finds(CutOffRerun::Unfinished);
    hub.rerun_cut_off_jobs(&daemon, now).await.unwrap();
    assert_eq!(held(&hub).await, ["rust"]);
    assert!(alerts(&hub, AlertKind::JobsRerun).await.is_empty());
    daemon.rerun_finds(CutOffRerun::Rerun);
    hub.rerun_cut_off_jobs(&daemon, now).await.unwrap();
    assert!(held(&hub).await.is_empty());
    let reran = alerts(&hub, AlertKind::JobsRerun).await;
    assert_eq!(reran.len(), 1);
    assert!(
        reran[0].contains("rust of https://forge.example/team/repo/actions/runs/7"),
        "{}",
        reran[0]
    );
    assert!(reran[0].contains("machine laptop"), "{}", reran[0]);
    let reported = daemon.reran();
    let [job] = &reported[..] else {
        panic!("the hub's own spaces hear of the rerun once: {reported:?}");
    };
    assert_eq!(
        (job.name.as_str(), job.machine.as_str()),
        ("rust", "laptop")
    );
    assert_eq!(job.source, cut_off(now).source);
}

#[tokio::test]
async fn a_job_no_machine_can_rerun_waits_until_it_is_given_up() {
    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root, "", &["laptop"]).await;
    let laptop = MemberId::from("laptop".to_owned());
    let stopped = UnixTime::now();
    hub.hear_cut_off(&laptop, vec![cut_off(stopped)])
        .await
        .unwrap();
    let daemon = StandIn::default();
    hub.rerun_cut_off_jobs(&daemon, stopped).await.unwrap();
    assert_eq!(held(&hub).await, ["rust"]);
    hub.rerun_cut_off_jobs(&daemon, stopped + PATIENCE)
        .await
        .unwrap();
    assert!(held(&hub).await.is_empty());
    assert_eq!(alerts(&hub, AlertKind::RunnerFailed).await.len(), 1);
    assert!(alerts(&hub, AlertKind::JobsRerun).await.is_empty());
}

#[tokio::test]
async fn a_job_that_needs_no_rerun_goes_without_a_notice() {
    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root, "", &["laptop"]).await;
    let laptop = MemberId::from("laptop".to_owned());
    let now = UnixTime::now();
    hub.hear_cut_off(&laptop, vec![cut_off(now)]).await.unwrap();
    let daemon = StandIn::default();
    daemon.rerun_finds(CutOffRerun::Settled);
    hub.rerun_cut_off_jobs(&daemon, now).await.unwrap();
    assert!(held(&hub).await.is_empty());
    let alerts = hub.notifications.list(false, 50).await.unwrap();
    assert!(alerts.is_empty());
}

#[test]
fn a_failed_try_passes_the_rerun_on_and_names_why_none_could() {
    let failed = || Err(anyhow!("the forge is unreachable"));
    assert!(!answered(&failed()));
    assert!(!answered(&Ok(CutOffRerun::NoLogin)));
    let reran = latest(failed(), Ok(CutOffRerun::Rerun));
    assert_eq!(reran.unwrap(), CutOffRerun::Rerun);
    let without_login = latest(failed(), Ok(CutOffRerun::NoLogin));
    assert!(without_login.is_err());
    let later_failure = latest(Ok(CutOffRerun::NoLogin), failed());
    assert!(later_failure.is_err());
}

#[tokio::test]
async fn settling_a_handed_attempt_keeps_the_next_handoff() {
    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root, "", &["laptop"]).await;
    let laptop = MemberId::from("laptop".to_owned());
    let first = cut_off(UnixTime::now());
    let mut next = first.clone();
    next.handle = Some("second".into());
    hub.hear_cut_off(&laptop, vec![first.clone()])
        .await
        .unwrap();
    hub.hear_cut_off(&laptop, vec![next.clone()]).await.unwrap();
    hub.store
        .write(move |tx| {
            forget(tx, &first);
            Ok(())
        })
        .await
        .unwrap();
    assert_eq!(held_jobs(&hub.store.state())[0].job, next);
}

#[tokio::test]
async fn a_machines_rerun_reaches_every_other_machine_and_the_hub_at_once() {
    let root = tempfile::tempdir().unwrap();
    let ids = ["laptop", "desk", "server"];
    let hub = hub(&root, "", &ids).await;
    let heard = Arc::new(Mutex::new(Vec::new()));
    // Neither answers until both have heard, as calls in turn never would.
    let both = Arc::new(tokio::sync::Barrier::new(2));
    let links = ids.map(|id| {
        let (heard, both) = (heard.clone(), both.clone());
        test_support::answering_async(move |call| {
            let Call::JobReran { job } = call else {
                panic!("{call:?}");
            };
            heard.lock().unwrap().push((id, job.name));
            let both = both.clone();
            async move {
                both.wait().await;
                Reply::Delivered
            }
        })
    });
    let members = ids.map(|id| MemberId::from(id.to_owned()));
    let registrations: Vec<_> = (members.iter().zip(&links))
        .map(|(member, link)| {
            let registration = hub.links.register(member, member.as_str()).unwrap();
            registration.serve_calls(link.opener.clone());
            registration
        })
        .collect();
    let daemon = StandIn::default();
    let job = cut_off(UnixTime::now());
    let job = RerunJob {
        run: job.run,
        name: job.name,
        source: job.source,
        cut_off_by: job.cut_off_by,
        machine: "laptop".into(),
    };

    let hearing = hub.hear_rerun(&daemon, &members[0], &job);
    guard("the relay", hearing).await.unwrap();

    let mut heard = heard.lock().unwrap().clone();
    heard.sort();
    assert_eq!(heard, [("desk", "rust".into()), ("server", "rust".into())]);
    assert_eq!(daemon.reran(), [job]);
    drop(registrations);
}
