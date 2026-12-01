//! `unowned_issue` triggers firing through the daemon's launch for the
//! issues a stand-in forge lists, once nobody has owned them for the delay.
use shoal_daemon_base::callers::Caller;
use std::time::Duration;

use shoal_forge::test_support::{Received, Server};
use shoal_forge_types::{backends::ForgeKind, items::reference::ItemRef};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::triggers::{Fired, PendingIssue, RunOrigin, RunOutcome, WebhookRequest};

use crate::{
    stand_in::Fixture,
    time::UnixTime,
    triggers::tests::{outcomes, pass, runs, runs_of},
};

const MINUTE: Duration = Duration::from_secs(60);
const DAY: Duration = Duration::from_secs(24 * 3600);

const FIX_MAIN: &str = "[triggers.fix-main]\non = 'unowned_issue'\nlabel = 'main-broken'\n\
                        priority = 'urgent'\nagent = 'claude'\n";

const BLOCKING: &str = "[triggers.unblock]\non = 'unowned_issue'\nblocking = true\n\
                        agent = 'claude'\ntask = 'Unblock {{ blocked_spaces }}'\n";

/// A repository on a stand-in Forgejo whose one open issue, #12, carries
/// `main-broken`, with the triggers `config`.
struct Forge {
    fixture: Fixture,
    server: Server,
}

impl Forge {
    async fn new(config: &str) -> Self {
        let fixture = Fixture::new(config).await;
        let server = Server::start(reply);
        let url = format!("http://{}/team/repo", server.host);
        fixture.place_on_forge(&url, ForgeKind::Forgejo);
        fixture.configure(&format!(
            "[machine.forges.\"{}\"]\ntype = \"forgejo\"\nuser_token = \"user\"\n",
            server.host
        ));
        Self { fixture, server }
    }

    fn issue(&self) -> ItemRef {
        format!("http://{}/team/repo/issues/12", self.server.host)
            .parse()
            .unwrap()
    }

    /// Have a space that is not done link the issue as assigned, or stop.
    fn assign(&self, assigned: bool) {
        let mut issues = self.fixture.recorded.assigned.lock().unwrap();
        match assigned {
            true => issues.insert(self.issue()),
            false => issues.remove(&self.issue()),
        };
    }

    /// The issue lists read, which each pass of the triggers makes once.
    fn listings(&self) -> usize {
        let listing = "GET /api/v1/repos/team/repo/issues?";
        (self.server.received().iter())
            .filter(|request| request.line.starts_with(listing))
            .count()
    }
}

/// The forge's answer: issue #12 open with its label, alone in a listing,
/// whose short page is its last, or read on its own; #11 is gone.
fn reply(request: &Received) -> (u16, Vec<String>, Vec<u8>) {
    if request
        .line
        .starts_with("GET /api/v1/repos/team/repo/issues/11 ")
    {
        return (404, Vec::new(), b"{}".to_vec());
    }
    let issue =
        r#"{"number":12,"title":"main fails","state":"open","labels":[{"name":"main-broken"}]}"#;
    let body = match request
        .line
        .starts_with("GET /api/v1/repos/team/repo/issues?")
    {
        true => format!("[{issue}]"),
        false => issue.to_owned(),
    };
    (200, Vec::new(), body.into_bytes())
}

#[tokio::test]
async fn a_labelled_issue_unowned_for_the_delay_starts_one_urgent_agent() {
    let forge = Forge::new(FIX_MAIN).await;
    let fixture = &forge.fixture;
    let start = UnixTime::now();

    pass(fixture, start).await;
    pass(fixture, start + 9 * MINUTE).await;
    assert!(runs(fixture, "fix-main").await.is_empty());

    pass(fixture, start + 10 * MINUTE).await;
    let runs = runs(fixture, "fix-main").await;
    assert_eq!(outcomes(&runs), [RunOutcome::Started]);
    assert_eq!(runs[0].issue.as_ref(), Some(&forge.issue()));
    let launched = fixture.recorded.launched.lock().unwrap().clone();
    let launch = &launched[0].1;
    assert_eq!(launch.priority.unwrap().to_string(), "urgent");
    let issue = launch.issue.as_ref().and_then(|issue| issue.named());
    assert_eq!(issue.unwrap().to_string(), forge.issue().to_string());
    // Each pass lists the label's issues once, and passes within a minute
    // of the last read nothing.
    pass(fixture, start + 10 * MINUTE + Duration::from_secs(30)).await;
    assert_eq!(forge.listings(), 3);
}

#[tokio::test]
async fn an_issue_a_space_or_a_queued_launch_works_on_never_fires() {
    let forge = Forge::new(FIX_MAIN).await;
    let fixture = &forge.fixture;
    let start = UnixTime::now();
    forge.assign(true);
    pass(fixture, start).await;
    pass(fixture, start + 11 * MINUTE).await;

    forge.assign(false);
    fixture
        .recorded
        .queued_issues
        .lock()
        .unwrap()
        .insert(forge.issue());
    pass(fixture, start + 22 * MINUTE).await;
    pass(fixture, start + 33 * MINUTE).await;

    assert!(runs(fixture, "fix-main").await.is_empty());
}

#[tokio::test]
async fn an_owner_coming_and_going_restarts_the_delay() {
    let forge = Forge::new(FIX_MAIN).await;
    let fixture = &forge.fixture;
    let start = UnixTime::now();
    pass(fixture, start).await;
    forge.assign(true);
    pass(fixture, start + 8 * MINUTE).await;
    forge.assign(false);
    pass(fixture, start + 9 * MINUTE).await;

    pass(fixture, start + 18 * MINUTE).await;
    assert!(runs(fixture, "fix-main").await.is_empty());
    pass(fixture, start + 19 * MINUTE).await;
    assert_eq!(
        outcomes(&runs(fixture, "fix-main").await),
        [RunOutcome::Started]
    );
}

#[tokio::test]
async fn an_issue_left_open_by_its_owner_starts_again_after_the_key_window() {
    let forge = Forge::new(FIX_MAIN).await;
    let fixture = &forge.fixture;
    let start = UnixTime::now();
    pass(fixture, start).await;
    let fired = start + 10 * MINUTE;
    pass(fixture, fired).await;
    // The started space works on it, then finishes with the issue open.
    forge.assign(true);
    pass(fixture, fired + 30 * MINUTE).await;
    forge.assign(false);
    pass(fixture, fired + 60 * MINUTE).await;

    // Past the delay, the key of the first run holds a second, once.
    pass(fixture, fired + 70 * MINUTE).await;
    pass(fixture, fired + 80 * MINUTE).await;
    pass(fixture, fired + DAY).await;
    assert_eq!(
        outcomes(&runs(fixture, "fix-main").await),
        [RunOutcome::Started, RunOutcome::Duplicate]
    );
    pass(fixture, fired + 70 * MINUTE + DAY).await;
    assert_eq!(
        outcomes(&runs(fixture, "fix-main").await),
        [
            RunOutcome::Started,
            RunOutcome::Duplicate,
            RunOutcome::Started
        ]
    );
}

#[tokio::test]
async fn the_unowned_time_survives_a_restart() {
    let forge = Forge::new(FIX_MAIN).await;
    let fixture = &forge.fixture;
    let start = UnixTime::now();
    pass(fixture, start).await;

    let restarted = fixture.restarted().await;
    let daemon = fixture.daemon();
    restarted.trigger_pass(&daemon, start + 10 * MINUTE).await;

    let runs = runs_of(&restarted, fixture, "fix-main").await;
    assert_eq!(outcomes(&runs), [RunOutcome::Started]);
}

#[tokio::test]
async fn a_blocking_trigger_starts_on_an_issue_a_space_waits_for() {
    let forge = Forge::new(BLOCKING).await;
    let fixture = &forge.fixture;
    let blocked = SpaceId::from("blocked-space");
    let start = UnixTime::now();
    pass(fixture, start).await;
    fixture
        .recorded
        .blocking
        .lock()
        .unwrap()
        .insert(forge.issue(), vec![blocked]);
    pass(fixture, start + MINUTE).await;
    pass(fixture, start + 11 * MINUTE).await;

    let runs = runs(fixture, "unblock").await;
    assert_eq!(outcomes(&runs), [RunOutcome::Started]);
    assert_eq!(fixture.recorded.tasks(), [["Unblock [\"blocked-space\"]"]]);
    // Without a label it lists nothing, and reads the issue it fires for.
    assert_eq!(forge.listings(), 0);
}

#[tokio::test]
async fn a_paused_trigger_counts_its_delay_from_its_resume() {
    let forge = Forge::new(FIX_MAIN).await;
    let fixture = &forge.fixture;
    let daemon = fixture.daemon();
    let context = fixture.context();
    let start = UnixTime::now();
    pass(fixture, start).await;
    let runner = &fixture.runner;
    (runner.pause_trigger(&*daemon, context.clone(), "fix-main", true, Caller::root()))
        .await
        .unwrap();
    pass(fixture, start + 11 * MINUTE).await;
    assert!(runs(fixture, "fix-main").await.is_empty());

    (runner.pause_trigger(&*daemon, context, "fix-main", false, Caller::root()))
        .await
        .unwrap();
    pass(fixture, start + 12 * MINUTE).await;
    pass(fixture, start + 21 * MINUTE).await;
    assert!(runs(fixture, "fix-main").await.is_empty());
    pass(fixture, start + 22 * MINUTE).await;
    assert_eq!(
        outcomes(&runs(fixture, "fix-main").await),
        [RunOutcome::Started]
    );
}

#[tokio::test]
async fn a_manual_run_fires_at_once_for_each_unowned_issue() {
    let forge = Forge::new(FIX_MAIN).await;
    let fixture = &forge.fixture;
    let daemon = fixture.daemon();
    let run = |request| {
        let context = fixture.context();
        (fixture.runner).run_trigger(&daemon, context, "fix-main", request, Caller::root())
    };

    let fired = run(None).await.unwrap();

    let [Fired::Ran { run: ran }] = &fired[..] else {
        panic!("{fired:?}");
    };
    assert_eq!(
        (ran.outcome, ran.origin),
        (RunOutcome::Started, RunOrigin::Manual)
    );
    assert_eq!(ran.issue.as_ref(), Some(&forge.issue()));
    // A sample request is a webhook trigger's.
    assert!(run(Some(WebhookRequest::default())).await.is_err());
}

#[tokio::test]
async fn the_listing_shows_when_each_unowned_issue_fires() {
    let forge = Forge::new(FIX_MAIN).await;
    let fixture = &forge.fixture;
    let start = UnixTime::now();
    pass(fixture, start).await;

    let daemon = fixture.daemon();
    let listed = (fixture.runner.list_triggers(&*daemon, fixture.context()))
        .await
        .unwrap();

    let pending = PendingIssue {
        url: forge.issue(),
        unowned_since: start,
        due_at: start + 10 * MINUTE,
    };
    assert_eq!(listed[0].pending, [pending]);
}

#[tokio::test]
async fn two_triggers_matching_one_issue_start_one_agent_in_a_pass() {
    let plan = "[triggers.plan-main]\non = 'unowned_issue'\nlabel = 'main-broken'\n\
                agent = 'claude'\nmode = 'plan'\n";
    let forge = Forge::new(&format!("{FIX_MAIN}{plan}")).await;
    let fixture = &forge.fixture;
    let start = UnixTime::now();
    pass(fixture, start).await;

    pass(fixture, start + 10 * MINUTE).await;

    let started = runs(fixture, "fix-main").await.len() + runs(fixture, "plan-main").await.len();
    assert_eq!(started, 1);
    assert_eq!(fixture.recorded.tasks().len(), 1);
}

#[tokio::test]
async fn a_run_on_another_issue_owns_that_issue_for_later_triggers() {
    let forge = Forge::new("").await;
    let fixture = &forge.fixture;
    let other = format!("http://{}/team/repo/issues/13", forge.server.host);
    // `a-plan` matches #12 but starts on #13, which `b-unblock` matches.
    *fixture.recorded.local.lock().unwrap() = format!(
        "[triggers.a-plan]\non = 'unowned_issue'\nlabel = 'main-broken'\nagent = 'claude'\n\
         issue = '{other}'\n\
         [triggers.b-unblock]\non = 'unowned_issue'\nblocking = true\nagent = 'claude'\n"
    );
    let blocked = SpaceId::from("blocked-space");
    let issue = other.parse::<ItemRef>().unwrap();
    fixture
        .recorded
        .blocking
        .lock()
        .unwrap()
        .insert(issue, vec![blocked]);
    let start = UnixTime::now();
    pass(fixture, start).await;

    pass(fixture, start + 10 * MINUTE).await;

    assert_eq!(
        outcomes(&runs(fixture, "a-plan").await),
        [RunOutcome::Started]
    );
    assert!(runs(fixture, "b-unblock").await.is_empty());
}

/// A trigger that matches #12 and #13 through blockers and starts on #13,
/// whichever it fires for.
async fn starting_on_13() -> Forge {
    let forge = Forge::new("").await;
    let host = forge.server.host.clone();
    let issue = |number: u32| format!("http://{host}/team/repo/issues/{number}");
    *forge.fixture.recorded.local.lock().unwrap() = format!(
        "[triggers.unblock]\non = 'unowned_issue'\nblocking = true\nagent = 'claude'\n\
         issue = '{}'\n",
        issue(13)
    );
    for number in [12, 13] {
        let blocked = vec![SpaceId::from("blocked-space")];
        let mut blocking = forge.fixture.recorded.blocking.lock().unwrap();
        blocking.insert(issue(number).parse().unwrap(), blocked);
    }
    forge
}

#[tokio::test]
async fn a_pass_fires_for_no_issue_an_earlier_run_of_it_took() {
    let forge = starting_on_13().await;
    let fixture = &forge.fixture;
    let start = UnixTime::now();
    pass(fixture, start).await;

    pass(fixture, start + 10 * MINUTE).await;

    let runs = runs(fixture, "unblock").await;
    assert_eq!(outcomes(&runs), [RunOutcome::Started]);
    assert_eq!(runs[0].issue.as_ref(), Some(&forge.issue()));
}

#[tokio::test]
async fn a_manual_run_fires_for_no_issue_an_earlier_run_of_it_took() {
    let forge = starting_on_13().await;
    let fixture = &forge.fixture;
    let daemon = fixture.daemon();
    let context = fixture.context();

    let fired = (fixture
        .runner
        .run_trigger(&daemon, context, "unblock", None, Caller::root()))
    .await
    .unwrap();

    assert_eq!(fired.len(), 1, "{fired:?}");
}

#[tokio::test]
async fn an_issue_that_cannot_be_read_fails_alone() {
    let forge = Forge::new(BLOCKING).await;
    let fixture = &forge.fixture;
    let gone = format!("http://{}/team/repo/issues/11", forge.server.host);
    let gone: ItemRef = gone.parse().unwrap();
    for issue in [gone.clone(), forge.issue()] {
        let blocked = vec![SpaceId::from("blocked-space")];
        fixture
            .recorded
            .blocking
            .lock()
            .unwrap()
            .insert(issue, blocked);
    }
    let start = UnixTime::now();
    pass(fixture, start).await;

    pass(fixture, start + 10 * MINUTE).await;

    let first = runs(fixture, "unblock").await;
    assert_eq!(outcomes(&first), [RunOutcome::Failed, RunOutcome::Started]);
    assert_eq!(first[0].issue.as_ref(), Some(&gone));
    // The failed issue waits out the delay again; the other is held a day.
    pass(fixture, start + 15 * MINUTE).await;
    pass(fixture, start + 20 * MINUTE).await;
    assert_eq!(
        outcomes(&runs(fixture, "unblock").await),
        [RunOutcome::Failed, RunOutcome::Started, RunOutcome::Failed]
    );
}
