use shoal_core::test_support::stalls::guard;
use shoal_daemon_base::callers::Caller;
use std::{net::SocketAddr, sync::Arc};

use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;
use shoal_protocol::alerts::AlertKind;
use shoal_protocol::triggers::{Fired, RunOrigin, RunOutcome, TriggerRun, WebhookRequest};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    sync::Semaphore,
};

use super::{MAX_BODY, MAX_DELIVERIES, accept, failing::GIVEN_UP_AFTER};
use crate::{
    stand_in::Fixture,
    time::UnixTime,
    triggers::{
        Configured,
        state::deliveries,
        tests::{outcomes, pass, runs},
    },
};

const SECRET: &str = "s3cret";

const LABELLED: &str = "[secrets.HOOK]\nvalue = { cmd = ['printf', 's3cret'] }\n\
    [triggers.labelled]\non = 'webhook'\nsecret = 'HOOK'\nsignature = 'forgejo'\n\
    mode = 'chat'\nagent = 'claude'\nname = 'Labelled'\noverlap = 'parallel'\n\
    issue = '{{ payload.issue.number }}'\ntask = 'Handle {{ payload.issue.title }}'\n\
    filter = [{ path = 'headers.x-forgejo-event', equals = 'issues' },\n\
              { path = 'payload.issue.labels[].name', equals = 'agent' }]\n";

const ISSUE: &str = r#"{"action":"label_updated","issue":{"number":42,"title":"Crash","labels":[{"name":"agent"}]}}"#;

async fn listening(triggers: &str) -> (Fixture, SocketAddr) {
    listening_with(triggers, MAX_DELIVERIES).await
}

async fn listening_with(triggers: &str, permits: usize) -> (Fixture, SocketAddr) {
    let fixture = Fixture::new(triggers).await;
    fixture.configure("[machine.webhooks]\nlisten = '127.0.0.1:0'\n");
    let (runner, daemon) = (fixture.runner.clone(), fixture.daemon());
    let address = runner.webhook_address(&*daemon);
    let listener = (runner.bind_webhooks(address).await).unwrap();
    let address = listener.local_addr().unwrap();
    let deliveries = Arc::new(Semaphore::new(permits));
    tokio::spawn(async move { accept(&runner, &daemon, &deliveries, Some(&listener)).await });
    (fixture, address)
}

async fn post(address: SocketAddr, path: &str, headers: &[(&str, &str)], body: &[u8]) -> u16 {
    let mut head = format!(
        "POST {path} HTTP/1.1\r\nHost: shoal\r\nConnection: close\r\nContent-Length: {}\r\n",
        body.len()
    );
    for (name, value) in headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str("\r\n");
    let mut stream = TcpStream::connect(address).await.unwrap();
    stream.write_all(head.as_bytes()).await.unwrap();
    // The listener may answer a body over its limit before taking all of it.
    let _ = stream.write_all(body).await;
    let mut response = Vec::new();
    let _ = stream.read_to_end(&mut response).await;
    let response = String::from_utf8_lossy(&response);
    let status = response.split(' ').nth(1).unwrap_or_default();
    status.parse().unwrap_or_else(|_| panic!("{response}"))
}

fn sign(secret: &str, body: &str) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).unwrap();
    mac.update(body.as_bytes());
    hex::encode(mac.finalize().into_bytes())
}

async fn deliver(address: SocketAddr, delivery: &str, secret: &str, body: &str) -> u16 {
    let signature = sign(secret, body);
    let headers = [
        ("Content-Type", "application/json"),
        ("X-Forgejo-Event", "issues"),
        ("X-Forgejo-Delivery", delivery),
        ("X-Forgejo-Signature", signature.as_str()),
    ];
    post(
        address,
        "/webhooks/repo/labelled",
        &headers,
        body.as_bytes(),
    )
    .await
}

/// The trigger's runs once it has `count` that ended, which an accepted
/// request records after its response.
async fn runs_once(fixture: &Fixture, count: usize) -> Vec<TriggerRun> {
    let mut changes = shoal_store::test_support::watches::Commits::new(&fixture.runner.store);
    let wait = async {
        loop {
            let runs = runs(fixture, "labelled").await;
            let launching = runs.iter().any(|run| run.outcome == RunOutcome::Launching);
            if runs.len() >= count && !launching {
                return runs;
            }
            changes.next().await;
        }
    };
    guard("the trigger's recorded runs", wait).await
}

#[tokio::test]
async fn a_signed_delivery_starts_its_run_once() {
    let (fixture, address) = listening(LABELLED).await;

    assert_eq!(deliver(address, "d-1", SECRET, ISSUE).await, 202);
    runs_once(&fixture, 1).await;
    assert_eq!(deliver(address, "d-1", SECRET, ISSUE).await, 202);

    let runs = runs_once(&fixture, 2).await;
    assert_eq!(
        outcomes(&runs),
        [RunOutcome::Started, RunOutcome::Duplicate]
    );
    let tasks = fixture.recorded.tasks();
    assert_eq!(tasks.len(), 1);
    assert!(tasks[0][0].contains(">Crash</data-"), "{:?}", tasks[0]);
}

#[tokio::test]
async fn a_request_no_active_trigger_takes_is_refused_without_a_run() {
    let (fixture, address) = listening(LABELLED).await;
    let body = ISSUE.as_bytes();

    // A wrong signature, an unknown route and another method.
    assert_eq!(deliver(address, "d-1", "guess", ISSUE).await, 404);
    assert_eq!(post(address, "/webhooks/repo/other", &[], body).await, 404);
    assert_eq!(post(address, "/webhooks/labelled", &[], body).await, 404);
    assert_eq!(
        post(address, "/webhooks/other/labelled", &[], body).await,
        404
    );
    let mut stream = TcpStream::connect(address).await.unwrap();
    (stream.write_all(
        b"GET /webhooks/repo/labelled HTTP/1.1\r\nHost: shoal\r\nConnection: close\r\n\r\n",
    ))
    .await
    .unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).await.unwrap();
    assert!(response.starts_with("HTTP/1.1 404"), "{response}");
    // A body over the limit.
    let large = vec![b' '; MAX_BODY + 1];
    assert_eq!(
        post(address, "/webhooks/repo/labelled", &[], &large).await,
        413
    );
    // A paused trigger.
    let daemon = fixture.daemon();
    (fixture.runner.pause_trigger(
        &*daemon,
        fixture.context(),
        "labelled",
        true,
        Caller::root(),
    ))
    .await
    .unwrap();
    assert_eq!(deliver(address, "d-2", SECRET, ISSUE).await, 404);

    // Each was refused before anything could fire.
    assert!(runs(&fixture, "labelled").await.is_empty());
}

#[tokio::test]
async fn a_repositorys_trigger_never_signs_with_a_global_secret() {
    // Another repository's agents receive the global secret.
    let local = LABELLED.replace(
        "[secrets.HOOK]\nvalue = { cmd = ['printf', 's3cret'] }\n",
        "",
    );
    let (fixture, address) = listening(&local).await;
    fixture.configure(
        "[machine.webhooks]\nlisten = '127.0.0.1:0'\n[secrets.HOOK]\nvalue = { cmd = ['printf', 's3cret'] }\n",
    );

    assert_eq!(deliver(address, "d-1", SECRET, ISSUE).await, 500);
    assert!(runs(&fixture, "labelled").await.is_empty());
}

#[tokio::test]
async fn a_delivery_accepted_before_a_pause_never_fires() {
    let fixture = Fixture::new(LABELLED).await;
    let daemon = fixture.daemon();
    let trigger = labelled(fixture.runner.configured_triggers(&*daemon).await);
    let delivery = (fixture
        .runner
        .keep_delivery(&trigger, UnixTime::now(), issue_request()))
    .await
    .unwrap();
    (fixture.runner.pause_trigger(
        &*daemon,
        fixture.context(),
        "labelled",
        true,
        Caller::root(),
    ))
    .await
    .unwrap();

    // Its firing waits for the firing claim, past the pause.
    (fixture
        .runner
        .fire_kept_delivery(&daemon, &trigger, delivery))
    .await
    .unwrap();

    assert!(runs(&fixture, "labelled").await.is_empty());
    assert!(fixture.recorded.tasks().is_empty());
    assert!(deliveries::all(&fixture.runner.store.state()).is_empty());
}

fn labelled(triggers: Vec<Configured>) -> Configured {
    (triggers.into_iter())
        .find(|trigger| trigger.name == "labelled")
        .unwrap()
}

fn issue_request() -> WebhookRequest {
    WebhookRequest {
        headers: vec![("X-Forgejo-Event".into(), "issues".into())],
        query: Vec::new(),
        body: ISSUE.to_owned(),
    }
}

#[tokio::test]
async fn a_delivery_is_kept_before_it_is_accepted() {
    let (fixture, address) = listening(LABELLED).await;
    let firing = fixture.runner.claim_firing().await.unwrap();

    assert_eq!(deliver(address, "d-1", SECRET, ISSUE).await, 202);
    let kept = deliveries::all(&fixture.runner.store.state());
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].request.body, ISSUE);

    drop(firing);
    let runs = runs_once(&fixture, 1).await;
    assert_eq!(outcomes(&runs), [RunOutcome::Started]);
    assert!(deliveries::all(&fixture.runner.store.state()).is_empty());
}

#[tokio::test]
async fn a_delivery_accepted_before_a_restart_fires_once_after_it() {
    let mut fixture = Fixture::new(LABELLED).await;
    let trigger = labelled(fixture.runner.configured_triggers(&*fixture.daemon()).await);
    let at = UnixTime::now();
    (fixture.runner.keep_delivery(&trigger, at, issue_request()))
        .await
        .unwrap();

    fixture.restart().await;
    pass(&fixture, UnixTime::now()).await;
    pass(&fixture, UnixTime::now()).await;

    let runs = runs(&fixture, "labelled").await;
    assert_eq!(outcomes(&runs), [RunOutcome::Started]);
    assert_eq!(runs[0].at, at);
    assert_eq!(fixture.recorded.tasks().len(), 1);
    assert!(deliveries::all(&fixture.runner.store.state()).is_empty());
}

#[tokio::test]
async fn a_delivery_kept_through_a_day_of_downtime_still_fires() {
    let mut fixture = Fixture::new(LABELLED).await;
    let trigger = labelled(fixture.runner.configured_triggers(&*fixture.daemon()).await);
    let at = UnixTime::now();
    (fixture.runner.keep_delivery(&trigger, at, issue_request()))
        .await
        .unwrap();

    fixture.restart().await;
    pass(&fixture, at + 2 * GIVEN_UP_AFTER).await;

    let runs = runs(&fixture, "labelled").await;
    assert_eq!(outcomes(&runs), [RunOutcome::Started]);
    assert!(deliveries::all(&fixture.runner.store.state()).is_empty());
}

#[tokio::test]
async fn a_delivery_whose_firing_fails_for_a_day_is_given_up_and_told() {
    let fixture = Fixture::new(LABELLED).await;
    let trigger = labelled(fixture.runner.configured_triggers(&*fixture.daemon()).await);
    let start = UnixTime::now();
    (fixture
        .runner
        .keep_delivery(&trigger, start, issue_request()))
    .await
    .unwrap();
    fixture.recorded.local.lock().unwrap().clear();
    let given_up = || async {
        let alerts = fixture.runner.notifications.list(false, 50).await.unwrap();
        (alerts.into_iter())
            .filter(|alert| alert.kind == AlertKind::RunnerFailed)
            .map(|alert| alert.message)
            .collect::<Vec<_>>()
    };

    pass(&fixture, start).await;
    pass(&fixture, start + GIVEN_UP_AFTER / 2).await;
    assert_eq!(deliveries::all(&fixture.runner.store.state()).len(), 1);
    assert!(given_up().await.is_empty());
    pass(&fixture, start + GIVEN_UP_AFTER).await;

    assert!(deliveries::all(&fixture.runner.store.state()).is_empty());
    let told = given_up().await;
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains("trigger labelled"), "{told:?}");
    assert!(runs(&fixture, "labelled").await.is_empty());
}

#[tokio::test]
async fn a_delivery_fires_while_a_poll_waits_for_the_forge() {
    let polling = "[triggers.review]\non = 'pull_request'\nlabel = 'review'\nagent = 'claude'\n";
    let fixture = Fixture::new(&format!("{LABELLED}{polling}")).await;
    let (asked, asking) = std::sync::mpsc::channel();
    let (answer, answering) = std::sync::mpsc::channel::<()>();
    let held = std::sync::Mutex::new(Some((asked, answering)));
    let server = shoal_forge::test_support::Server::start(move |_| {
        // The first request waits until the test answers it.
        if let Some((asked, answering)) = held.lock().unwrap().take() {
            asked.send(()).unwrap();
            answering.recv().unwrap();
        }
        (200, Vec::new(), b"[]".to_vec())
    });
    fixture.place_on_forge(&format!("http://{}/team/repo", server.host));
    fixture.configure(&format!(
        "[machine.forges.\"{}\"]\ntype = \"forgejo\"\nuser_token = \"user\"\nagent_token = \"agent\"\n",
        server.host
    ));
    let (runner, daemon) = (fixture.runner.clone(), fixture.daemon());
    let polled = tokio::spawn(async move { runner.trigger_pass(&daemon, UnixTime::now()).await });
    let waiting = tokio::task::spawn_blocking(move || asking.recv());
    guard("the poll's forge request", waiting)
        .await
        .unwrap()
        .unwrap();

    let daemon = fixture.daemon();
    let trigger = labelled(fixture.runner.configured_triggers(&*daemon).await);
    let delivery = (fixture
        .runner
        .keep_delivery(&trigger, UnixTime::now(), issue_request()))
    .await
    .unwrap();
    let firing = fixture
        .runner
        .fire_kept_delivery(&daemon, &trigger, delivery);
    guard("the delivery's firing", firing).await.unwrap();
    assert_eq!(
        outcomes(&runs(&fixture, "labelled").await),
        [RunOutcome::Started]
    );

    answer.send(()).unwrap();
    guard("the poll", polled).await.unwrap();
}

#[tokio::test]
async fn a_filtered_delivery_is_accepted_like_any_other() {
    let (fixture, address) = listening(LABELLED).await;
    let unlabelled = r#"{"issue":{"number":7,"title":"Typo","labels":[]}}"#;

    assert_eq!(deliver(address, "d-1", SECRET, unlabelled).await, 202);
    // The labelled delivery after it fires once the filter dropped the first.
    assert_eq!(deliver(address, "d-2", SECRET, ISSUE).await, 202);

    let runs = runs_once(&fixture, 1).await;
    assert_eq!(outcomes(&runs), [RunOutcome::Started]);
    assert_eq!(fixture.recorded.tasks().len(), 1);
}

#[tokio::test]
async fn a_request_past_the_deliveries_in_flight_is_turned_away() {
    let (fixture, address) = listening_with(LABELLED, 0).await;

    assert_eq!(deliver(address, "d-1", SECRET, ISSUE).await, 503);
    assert!(runs(&fixture, "labelled").await.is_empty());
}

#[tokio::test]
async fn without_listen_no_port_opens() {
    let fixture = Fixture::new(LABELLED).await;
    let address = fixture.runner.webhook_address(&*fixture.daemon());
    assert_eq!(address, None);
    assert!(fixture.runner.bind_webhooks(address).await.is_none());
}

#[tokio::test]
async fn a_sample_request_fires_unsigned_and_names_the_condition_that_drops_it() {
    let fixture = Fixture::new(LABELLED).await;
    let daemon = fixture.daemon();
    let run = |request| {
        fixture.runner.run_trigger(
            &daemon,
            fixture.context(),
            "labelled",
            Some(request),
            Caller::root(),
        )
    };
    let sample = |body: &str| WebhookRequest {
        headers: vec![("X-Forgejo-Event".into(), "issues".into())],
        query: Vec::new(),
        body: body.to_owned(),
    };

    let unlabelled = r#"{"issue":{"number":7,"labels":[]}}"#;
    let dropped = run(sample(unlabelled)).await.unwrap();
    let ran = run(sample(ISSUE)).await.unwrap();

    let [Fired::Dropped { condition, .. }] = &dropped[..] else {
        panic!("{dropped:?}");
    };
    assert!(
        condition.starts_with("payload.issue.labels[].name"),
        "{condition}"
    );
    let [Fired::Ran { run }] = &ran[..] else {
        panic!("{ran:?}");
    };
    assert_eq!(
        (run.outcome, run.origin),
        (RunOutcome::Started, RunOrigin::Manual)
    );
}

#[tokio::test(start_paused = true)]
async fn a_secret_command_that_never_answers_fails_the_delivery() {
    let secret = shoal_core::secrets::Secret {
        value: shoal_protocol::config::value::Value::Cmd {
            cmd: vec!["sleep".into(), "3600".into()],
            on: None,
        },
        tools: Vec::new(),
        requires_approval: false,
        approval_lifetime: Default::default(),
    };

    let values = shoal_core::config::values::Values::new(Default::default());
    let error = super::delivery::fetch_secret("HOOK", &secret, &values)
        .await
        .unwrap_err();

    assert!(format!("{error:#}").contains("secrets.HOOK"), "{error:#}");
}
