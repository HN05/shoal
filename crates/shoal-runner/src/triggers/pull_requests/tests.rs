use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;

use serde_json::json;
use shoal_core::triggers::Source;
use shoal_daemon_base::callers::Caller;
use shoal_forge::test_support::{Received, Server};
use shoal_forge_types::items::reference::ItemRef;
use shoal_protocol::launches::StartTarget;
use shoal_protocol::test_support;
use shoal_protocol::triggers::{Fired, RunOrigin, RunOutcome};

use crate::{
    stand_in::Fixture,
    time::UnixTime,
    triggers::{
        state,
        tests::{outcomes, pass, runs},
    },
};

const MINUTE: Duration = Duration::from_secs(60);

const CONSUMED: &str = "[triggers.review]\non = 'pull_request'\nlabel = 'review'\nconsume = true\n\
                        mode = 'review'\nagent = 'claude'\n";

const KEPT: &str = "[triggers.review]\non = 'pull_request'\nlabel = 'review'\nagent = 'claude'\n";

struct Pull {
    labelled: bool,
    open: bool,
    head: &'static str,
    refuse_edit: bool,
    refuse_reads_after_edit: bool,
    refuse_reads: bool,
}

struct Forge {
    fixture: Fixture,
    server: Server,
    pull: Arc<Mutex<Pull>>,
}

impl Forge {
    async fn new(config: &str) -> Self {
        let fixture = Fixture::new(config).await;
        let pull = Arc::new(Mutex::new(Pull {
            labelled: true,
            open: true,
            head: "abc",
            refuse_edit: false,
            refuse_reads_after_edit: false,
            refuse_reads: false,
        }));
        let held = pull.clone();
        let server = Server::start(move |request| reply(&held, request));
        let url = format!("http://{}/team/repo", server.host);
        fixture.place_on_forge(&url);
        fixture.configure(&format!(
            "[machine.forges.\"{}\"]\ntype = \"forgejo\"\nuser_token = \"user\"\nagent_token = \"agent\"\n",
            server.host
        ));
        Self {
            fixture,
            server,
            pull,
        }
    }

    fn pr(&self) -> ItemRef {
        format!("http://{}/team/repo/pulls/7", self.server.host)
            .parse()
            .unwrap()
    }

    fn change(&self, change: impl FnOnce(&mut Pull)) {
        change(&mut self.pull.lock().unwrap());
    }

    fn labelled(&self) -> bool {
        self.pull.lock().unwrap().labelled
    }

    fn label_tokens(&self) -> Vec<String> {
        (self.server.received().iter())
            .filter(|request| request.line.starts_with("PUT "))
            .map(|request| {
                request
                    .header("authorization")
                    .unwrap_or_default()
                    .to_owned()
            })
            .collect()
    }

    fn launched_prs(&self) -> Vec<Option<ItemRef>> {
        let launched = self.fixture.recorded.launched.lock().unwrap().clone();
        (launched.into_iter())
            .map(|(_, launch)| match launch.target {
                Some(StartTarget::Pull(pull)) => Some(pull),
                _ => None,
            })
            .collect()
    }
}

fn reply(pull: &Mutex<Pull>, request: &Received) -> (u16, Vec<String>, Vec<u8>) {
    let mut pull = pull.lock().unwrap();
    let labels_of = |pull: &Pull| match pull.labelled {
        true => json!([{"name": "review"}]),
        false => json!([]),
    };
    let body = if request
        .line
        .starts_with("GET /api/v1/repos/team/repo/issues?")
    {
        match pull.labelled && pull.open {
            true => json!([{"number": 7, "pull_request": {}}]),
            false => json!([]),
        }
    } else if request.line == "GET /api/v1/repos/team/repo/pulls/7" {
        // A failure no client sends again, whose resends would wait
        // seconds of real time.
        if pull.refuse_reads {
            return (403, Vec::new(), b"{}".to_vec());
        }
        let state = if pull.open { "open" } else { "closed" };
        json!({"number": 7, "title": "Cache the listing", "state": state,
               "labels": labels_of(&pull), "draft": false, "user": {"login": "alice"},
               "head": {"ref": "topic", "sha": pull.head}, "base": {"ref": "main"},
               "requested_reviewers": []})
    } else if request.line == "PUT /api/v1/repos/team/repo/issues/7/labels" {
        if std::mem::take(&mut pull.refuse_edit) {
            return (500, Vec::new(), b"{}".to_vec());
        }
        pull.labelled = false;
        pull.refuse_reads = pull.refuse_reads_after_edit;
        labels_of(&pull)
    } else {
        return (404, Vec::new(), b"{}".to_vec());
    };
    (200, Vec::new(), body.to_string().into_bytes())
}

#[tokio::test]
async fn a_consumed_label_starts_one_reviewer_per_addition_and_goes() {
    let forge = Forge::new(CONSUMED).await;
    let fixture = &forge.fixture;
    let start = UnixTime::now();

    pass(fixture, start).await;
    assert!(!forge.labelled());
    pass(fixture, start + MINUTE).await;
    // Added again within the key window, for the same head.
    forge.change(|pull| pull.labelled = true);
    pass(fixture, start + 2 * MINUTE).await;

    let runs = runs(fixture, "review").await;
    assert_eq!(outcomes(&runs), [RunOutcome::Started, RunOutcome::Started]);
    assert_eq!(runs[0].item.as_ref(), Some(&forge.pr()));
    assert!(!forge.labelled());
    assert_eq!(forge.label_tokens(), ["token agent", "token agent"]);
    let launched = fixture.recorded.launched.lock().unwrap().clone();
    assert_eq!(launched[0].1.mode.as_ref().unwrap().as_str(), "review");
}

#[tokio::test]
async fn a_label_left_after_its_run_goes_without_another_run() {
    let forge = Forge::new(CONSUMED).await;
    let fixture = &forge.fixture;
    let start = UnixTime::now();
    forge.change(|pull| pull.refuse_edit = true);

    pass(fixture, start).await;
    assert!(forge.labelled());
    pass(fixture, start + MINUTE).await;

    assert_eq!(
        outcomes(&runs(fixture, "review").await),
        [RunOutcome::Started]
    );
    assert!(!forge.labelled());
    assert_eq!(forge.launched_prs(), [Some(forge.pr())]);
}

#[tokio::test]
async fn a_request_taken_before_a_crash_only_loses_its_label() {
    let forge = Forge::new(CONSUMED).await;
    let fixture = &forge.fixture;
    let start = UnixTime::now();
    // What a crash after the firing took the request, before its launch,
    // leaves.
    let (scope, pr) = (fixture.repository().to_string(), forge.pr());
    (fixture.runner.store)
        .write(move |tx| {
            state::consumptions::take(tx, &scope, "review", &pr, start);
            Ok(())
        })
        .await
        .unwrap();

    pass(fixture, start + MINUTE).await;

    assert!(runs(fixture, "review").await.is_empty());
    assert!(!forge.labelled());
}

#[tokio::test]
async fn a_pr_closed_for_a_while_keeps_the_request_its_run_took() {
    let forge = Forge::new(CONSUMED).await;
    let fixture = &forge.fixture;
    let start = UnixTime::now();
    forge.change(|pull| pull.refuse_edit = true);
    pass(fixture, start).await;

    forge.change(|pull| pull.open = false);
    pass(fixture, start + MINUTE).await;
    forge.change(|pull| pull.open = true);
    pass(fixture, start + 2 * MINUTE).await;

    assert_eq!(
        outcomes(&runs(fixture, "review").await),
        [RunOutcome::Started]
    );
    assert!(!forge.labelled());
}

#[tokio::test]
async fn a_pr_that_cannot_be_read_keeps_the_request_its_run_took() {
    let forge = Forge::new(CONSUMED).await;
    let fixture = &forge.fixture;
    let start = UnixTime::now();
    forge.change(|pull| pull.refuse_edit = true);
    pass(fixture, start).await;

    // Still labelled, but unread, so the pass does not match it.
    forge.change(|pull| pull.refuse_reads = true);
    pass(fixture, start + MINUTE).await;
    assert!(forge.labelled());
    forge.change(|pull| pull.refuse_reads = false);
    pass(fixture, start + 2 * MINUTE).await;

    assert_eq!(
        outcomes(&runs(fixture, "review").await),
        [RunOutcome::Started]
    );
    assert!(!forge.labelled());
}

#[tokio::test]
async fn a_label_that_went_despite_an_error_leaves_the_next_addition_its_run() {
    let forge = Forge::new(CONSUMED).await;
    let fixture = &forge.fixture;
    let start = UnixTime::now();
    forge.change(|pull| pull.refuse_reads_after_edit = true);

    pass(fixture, start).await;
    assert!(!forge.labelled());
    // Added again before any pass saw the label gone.
    forge.change(|pull| {
        (pull.refuse_reads, pull.refuse_reads_after_edit) = (false, false);
        pull.labelled = true;
    });
    pass(fixture, start + MINUTE).await;

    let runs = runs(fixture, "review").await;
    assert_eq!(outcomes(&runs), [RunOutcome::Started, RunOutcome::Started]);
    assert!(!forge.labelled());
}

#[tokio::test]
async fn a_queued_run_leaves_the_next_addition_its_run() {
    let forge = Forge::new(&format!("{CONSUMED}overlap = 'queue'\n")).await;
    let fixture = &forge.fixture;
    let start = UnixTime::now();
    pass(fixture, start).await;
    let first = runs(fixture, "review").await[0].space_id.clone().unwrap();
    fixture.recorded.run_agent(&first);

    forge.change(|pull| pull.labelled = true);
    pass(fixture, start + MINUTE).await;
    assert!(!forge.labelled());
    // The queued run launches once the first reviewer stops.
    fixture.recorded.stop_agent(&first);
    pass(fixture, start + 2 * MINUTE).await;
    forge.change(|pull| pull.labelled = true);
    pass(fixture, start + 3 * MINUTE).await;

    // The third addition waits for the second reviewer, which still runs,
    // instead of counting as a duplicate of it.
    let runs = runs(fixture, "review").await;
    let queued = [RunOutcome::Started, RunOutcome::Started, RunOutcome::Queued];
    assert_eq!(outcomes(&runs), queued);
    assert!(!forge.labelled());
}

#[tokio::test]
async fn a_failed_run_leaves_the_label_for_the_next_pass() {
    let config = format!("{CONSUMED}task = 'Review {{{{ pull_request.missing }}}}'\n");
    let forge = Forge::new(&config).await;
    let fixture = &forge.fixture;
    let start = UnixTime::now();

    pass(fixture, start).await;
    pass(fixture, start + MINUTE).await;

    let runs = runs(fixture, "review").await;
    assert_eq!(outcomes(&runs), [RunOutcome::Failed, RunOutcome::Failed]);
    assert!(forge.labelled());
    assert!(forge.label_tokens().is_empty());
}

#[tokio::test]
async fn a_kept_label_starts_one_run_for_each_head() {
    let forge = Forge::new(KEPT).await;
    let fixture = &forge.fixture;
    let start = UnixTime::now();

    pass(fixture, start).await;
    pass(fixture, start + MINUTE).await;
    assert_eq!(runs(fixture, "review").await.len(), 1);
    forge.change(|pull| pull.head = "def");
    pass(fixture, start + 2 * MINUTE).await;

    let runs = runs(fixture, "review").await;
    assert_eq!(outcomes(&runs), [RunOutcome::Started, RunOutcome::Started]);
    assert_eq!(forge.launched_prs(), [Some(forge.pr()), Some(forge.pr())]);
    assert!(forge.labelled());
}

#[tokio::test]
async fn a_continuing_trigger_asks_its_reviewer_to_review_the_pr_s_new_head() {
    let forge = Forge::new(&format!("{CONSUMED}continue = true\n")).await;
    let fixture = &forge.fixture;
    let start = UnixTime::now();
    pass(fixture, start).await;
    let space = runs(fixture, "review").await[0].space_id.clone().unwrap();
    let chat = test_support::chat(space.as_str(), Some("repo"), "chat", "/repo".as_ref());
    fixture.recorded.spaces.lock().unwrap().push(chat);

    forge.change(|pull| {
        pull.head = "def";
        pull.labelled = true;
    });
    pass(fixture, start + 2 * MINUTE).await;

    let runs = runs(fixture, "review").await;
    assert_eq!(
        outcomes(&runs),
        [RunOutcome::Started, RunOutcome::Continued]
    );
    assert_eq!(runs[1].space_id.as_ref(), Some(&space));
    assert!(!forge.labelled());
    let requests = fixture.recorded.review_requests.lock().unwrap().clone();
    let [(reviewer, launch)] = requests.as_slice() else {
        panic!("one review request, not {requests:?}");
    };
    assert_eq!(reviewer, &space);
    assert_eq!(launch.target, Some(StartTarget::Pull(forge.pr())));
    assert!(fixture.recorded.messages.lock().unwrap().is_empty());
}

#[tokio::test]
async fn an_error_before_the_launch_gives_the_request_back() {
    let forge = Forge::new(&format!("{CONSUMED}continue = true\n")).await;
    let fixture = &forge.fixture;
    let start = UnixTime::now();
    pass(fixture, start).await;
    forge.change(|pull| pull.labelled = true);

    // Whether the trigger's space lives cannot be read, so the firing
    // stops short of its launch.
    fixture.recorded.spaces_fail.store(true, Ordering::SeqCst);
    pass(fixture, start + MINUTE).await;
    assert!(forge.labelled());
    fixture.recorded.spaces_fail.store(false, Ordering::SeqCst);
    pass(fixture, start + 2 * MINUTE).await;

    let runs = runs(fixture, "review").await;
    let retried = [RunOutcome::Started, RunOutcome::Failed, RunOutcome::Started];
    assert_eq!(outcomes(&runs), retried);
    assert!(!forge.labelled());
}

#[tokio::test]
async fn a_manual_run_fires_for_each_matched_pr_whatever_its_key() {
    let forge = Forge::new(KEPT).await;
    let fixture = &forge.fixture;
    let daemon = fixture.daemon();
    let run = || {
        let context = fixture.context();
        (fixture.runner).run_trigger(&daemon, context, "review", None, Caller::root())
    };

    run().await.unwrap();
    let fired = run().await.unwrap();

    let [Fired::Ran { run: ran }] = &fired[..] else {
        panic!("{fired:?}");
    };
    assert_eq!(
        (ran.outcome, ran.origin),
        (RunOutcome::Duplicate, RunOrigin::Manual)
    );
    assert_eq!(ran.item.as_ref(), Some(&forge.pr()));
}

#[tokio::test]
async fn a_pass_drops_its_reads_once_a_manual_run_fires_after_them() {
    let forge = Forge::new(CONSUMED).await;
    let (fixture, runner) = (&forge.fixture, &forge.fixture.runner);
    let daemon = fixture.daemon();
    let triggers = runner.configured_triggers(&*daemon).await;

    let read = runner.read_pull_requests(&*daemon, &triggers).await;
    let context = fixture.context();
    (runner.run_trigger(&daemon, context, "review", None, Caller::root()))
        .await
        .unwrap();
    let firing = runner.claim_firing().await.unwrap();
    let now = UnixTime::now();
    (runner.fire_pull_requests(&daemon, &firing, &triggers, read, now)).await;

    assert_eq!(
        outcomes(&runs(fixture, "review").await),
        [RunOutcome::Started]
    );
    assert_eq!(forge.launched_prs(), [Some(forge.pr())]);
}

/// A manual run whose first reads a pass at `passed_at` follows before its
/// claim.
async fn manual_run_after_a_pass(forge: &Forge, passed_at: UnixTime) -> Vec<Fired> {
    let (fixture, runner) = (&forge.fixture, &forge.fixture.runner);
    let daemon = fixture.daemon();
    let trigger = runner.configured_triggers(&*daemon).await.remove(0);
    let Source::PullRequest(source) = &trigger.trigger.source else {
        panic!("{:?}", trigger.trigger.source);
    };
    let passed = &AtomicBool::new(false);
    let (shared, configured) = (&*daemon, &trigger);
    let read = move || async move {
        let reads = runner.read_pulls(shared, configured, source).await;
        if !passed.swap(true, Ordering::SeqCst) {
            pass(fixture, passed_at).await;
        }
        reads
    };
    let (_firing, reads) = runner.claim_fresh(&trigger, read).await.unwrap();
    let now = UnixTime::now();
    let fired = runner.fire_pulls_now(&daemon, &trigger, source, reads.unwrap(), now);
    fired.await.unwrap()
}

#[tokio::test]
async fn a_manual_run_reads_again_once_a_pass_fires_after_its_reads() {
    let forge = Forge::new(CONSUMED).await;

    let fired = manual_run_after_a_pass(&forge, UnixTime::now()).await;

    assert!(fired.is_empty());
    assert_eq!(
        outcomes(&runs(&forge.fixture, "review").await),
        [RunOutcome::Started]
    );
    assert_eq!(forge.launched_prs(), [Some(forge.pr())]);
}

#[tokio::test]
async fn a_manual_run_reads_again_once_a_pass_removes_a_taken_label_after_its_reads() {
    let forge = Forge::new(CONSUMED).await;
    let start = UnixTime::now();
    forge.change(|pull| pull.refuse_edit = true);
    pass(&forge.fixture, start).await;
    assert!(forge.labelled());

    let fired = manual_run_after_a_pass(&forge, start + MINUTE).await;

    assert!(fired.is_empty());
    assert!(!forge.labelled());
    assert_eq!(
        outcomes(&runs(&forge.fixture, "review").await),
        [RunOutcome::Started]
    );
    assert_eq!(forge.launched_prs(), [Some(forge.pr())]);
}
