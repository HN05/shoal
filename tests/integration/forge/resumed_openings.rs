use std::{fs, process::Stdio};

use serde_json::json;

use super::{Fixture, Forge, pull};
use crate::support::{self, git};

/// Give the checkout a `pre-push` hook whose first run creates `first-push`
/// under the fixture's root, then fails once `release` exists there. Later
/// runs pass.
fn hold_the_first_push(fixture: &Fixture) {
    let root = fixture.root.path();
    let hooks = git(&fixture.repo, &["rev-parse", "--git-common-dir"]);
    let hook = fixture.repo.join(hooks.trim()).join("hooks/pre-push");
    let script = format!(
        "#!/bin/sh\nif mkdir '{root}/first-push' 2>/dev/null; then\n  \
         while [ ! -e '{root}/release' ]; do sleep 0.1; done\n  exit 1\nfi\n",
        root = root.display()
    );
    support::install_test_script(hook, script);
}

#[test]
fn a_restarted_daemon_resumes_the_pr_opening_its_exit_cut_off() {
    let mut fixture = Fixture::new(Forge::Forgejo, "");
    let root = fixture.root.path().to_path_buf();
    let remote = root.join("remote.git");
    git(&root, &["init", "--bare", "-q", remote.to_str().unwrap()]);
    git(
        &fixture.repo,
        &["config", "remote.origin.pushurl", remote.to_str().unwrap()],
    );
    fixture.respond(json!({
        "GET repos/team/project/pulls?state=open&limit=50&page=1": {"body": []},
        "POST repos/team/project/pulls": {"status": 201, "body": {"number": 9}},
        "GET repos/team/project/pulls/9": {"body": pull(9, "open", "Fix", &[])},
    }));
    hold_the_first_push(&fixture);
    let topic = fixture.id("topic");
    let mut cut_off = fixture
        .command()
        .args(["pr", "open", "--workspace", &topic])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    support::wait::wait_until("the push to reach its hook", || {
        root.join("first-push").exists()
    });

    fixture.base.restart();

    let url = format!("{}/pulls/9", fixture.web);
    let told = support::wait::wait_for("the resumed opening to tell the user its end", || {
        let alerts = fixture.ok(&["alert", "list"]);
        let alerts = alerts.as_array().unwrap();
        let ended = alerts.iter();
        let mut ended = ended.filter(|alert| alert["kind"] == "pull_opening_ended");
        ended.next().map(|alert| alert["message"].to_string())
    });
    assert!(told.contains(&format!("opened {url}")), "{told}");
    let requests = fixture.requests();
    let created = requests.iter();
    let created = created.filter(|request| request[0] == "POST repos/team/project/pulls");
    assert_eq!(created.count(), 1, "{requests:?}");
    let links = fixture.ok(&["status", &topic])["workspace"]["links"]["prs"].clone();
    assert_eq!(links, json!([{"kind": "pr", "url": url, "title": "Fix"}]));

    fs::write(root.join("release"), "").unwrap();
    cut_off.kill().unwrap();
    cut_off.wait().unwrap();
}
