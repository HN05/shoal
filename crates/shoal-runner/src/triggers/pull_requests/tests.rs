//! `pull_request` triggers firing through the daemon's launch for the PRs a
//! stand-in forge lists.
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::json;
use shoal_daemon_base::callers::Caller;
use shoal_forge::test_support::{Received, Server};
use shoal_forge_types::items::reference::ItemRef;
use shoal_protocol::launches::StartTarget;
use shoal_protocol::triggers::{Fired, RunOrigin, RunOutcome};

use crate::{
    stand_in::Fixture,
    time::UnixTime,
    triggers::tests::{outcomes, pass, runs},
};

const MINUTE: Duration = Duration::from_secs(60);

const KEPT: &str = "[triggers.review]\non = 'pull_request'\nlabel = 'review'\nagent = 'claude'\n";

/// PR #7 as the stand-in forge holds it.
struct Pull {
    labelled: bool,
    head: &'static str,
}

/// A repository on a stand-in Forgejo whose one open PR is #7, with the
/// triggers `config`.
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
            head: "abc",
        }));
        let held = pull.clone();
        let server = Server::start(move |request| reply(&held, request));
        let url = format!("http://{}/team/repo", server.host);
        fixture.place_on_forge(&url);
        fixture.configure(&format!(
            "[machine.forges.\"{}\"]\ntype = \"forgejo\"\nuser_token = \"user\"\n",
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

    /// The PR the launch of each run starts on.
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

/// The forge's answer: PR #7 alone in a listing of the label while it
/// carries it, and read on its own.
fn reply(pull: &Mutex<Pull>, request: &Received) -> (u16, Vec<String>, Vec<u8>) {
    let pull = pull.lock().unwrap();
    let labels_of = |pull: &Pull| match pull.labelled {
        true => json!([{"name": "review"}]),
        false => json!([]),
    };
    let body = if request
        .line
        .starts_with("GET /api/v1/repos/team/repo/issues?")
    {
        match pull.labelled {
            true => json!([{"number": 7, "pull_request": {}}]),
            false => json!([]),
        }
    } else if request.line == "GET /api/v1/repos/team/repo/pulls/7" {
        json!({"number": 7, "title": "Cache the listing", "state": "open",
               "labels": labels_of(&pull), "draft": false, "user": {"login": "alice"},
               "head": {"ref": "topic", "sha": pull.head}, "base": {"ref": "main"},
               "requested_reviewers": []})
    } else {
        return (404, Vec::new(), b"{}".to_vec());
    };
    (200, Vec::new(), body.to_string().into_bytes())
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
