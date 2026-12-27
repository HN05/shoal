use std::io::{BufRead as _, BufReader, Read as _};
use std::process::{Child, Stdio};
use std::sync::mpsc;
use std::thread;

use serde_json::Value;
use shoal_core::test_support::stalls;

use super::fixture::{Fixture, ask};
use crate::support::{printed, pty, wait::wait_for};

/// A running `view --live` whose output a test reads line by line.
struct Live {
    child: Child,
    lines: mpsc::Receiver<String>,
}

impl Live {
    fn start(fixture: &Fixture, args: &[&str]) -> Self {
        let mut child = (fixture.command().args(args))
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        let (sender, lines) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if sender.send(line).is_err() {
                    return;
                }
            }
        });
        Self { child, lines }
    }

    /// What `found` gives of the first line it takes.
    fn until<T>(&self, found: impl Fn(&str) -> Option<T>) -> T {
        loop {
            let line = stalls::receive("a line of the live view", &self.lines);
            if let Some(found) = found(&line) {
                return found;
            }
        }
    }

    fn change(&self, kind: &str) -> Value {
        self.until(|line| {
            let change: Value = serde_json::from_str(line).unwrap();
            (change["change"] == kind).then_some(change)
        })
    }

    fn line(&self, text: &str) {
        self.until(|line| line.contains(text).then_some(()));
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn a_live_view_prints_each_change_as_json_or_text() {
    let fixture = Fixture::new();
    fixture.add("first");
    let json = Live::start(&fixture, &["--json", "view", "s/name", "--live"]);
    let text = Live::start(&fixture, &["--text", "view", "s/name", "--live"]);
    let snapshot = json.change("snapshot");
    assert_eq!(snapshot["total"], 1, "{snapshot}");
    text.line("first");

    fixture.add("second");
    let added = json.change("added");
    assert_eq!(added["view"]["entity"]["name"], "second", "{added}");
    text.line("second");

    fixture.ok(&["set", &fixture.id("second"), "--name", "renamed"]);
    let changed = json.change("changed");
    assert_eq!(changed["view"]["entity"]["name"], "renamed", "{changed}");
    text.line("renamed");

    fixture.ok(&["rm", "--wait", &fixture.id("first"), "--yes"]);
    let removed = json.change("removed");
    assert_eq!(removed["entity"]["name"], "first", "{removed}");
    text.line("no longer listed");
}

/// A workspace with a thread, `t1`, and a submitted review whose one comment
/// is another thread.
fn reviewed() -> Fixture {
    let fixture = Fixture::new();
    fixture.add("first");
    let space = fixture.id("first");
    ask(&fixture, &space, "Which database?", &["Postgres?"]);
    let open = ["thread", "open", "Unclear name", "--space", &space];
    let comment = ["--severity", "nit", "--body", "Call it retries"];
    fixture.ok(&[open.as_slice(), &comment].concat());
    fixture.ok(&["review", "submit", "-s", &space, "--body", "One rename"]);
    fixture
}

#[test]
fn a_live_view_of_a_thread_shows_each_post() {
    let fixture = reviewed();
    let json = Live::start(&fixture, &["--json", "view", "s1/t1", "--live"]);
    let text = Live::start(&fixture, &["--text", "view", "s1/t1", "--live"]);
    let snapshot = json.change("snapshot");
    assert_eq!(snapshot["views"][0]["selector"], "s1/t1", "{snapshot}");
    text.line("Postgres?");

    fixture.ok(&["send", "s1/t1", "SQLite is enough"]);
    let changed = json.change("changed");
    assert!(
        changed.to_string().contains("SQLite is enough"),
        "{changed}"
    );
    text.line("SQLite is enough");
}

#[test]
fn a_live_view_of_a_review_shows_its_comments_resolved() {
    let fixture = reviewed();
    let space = fixture.id("first");
    let named = Live::start(&fixture, &["--json", "view", "s1/review1", "--live"]);
    let latest = ["--text", "view", "review", "--space", &space, "--live"];
    let latest = Live::start(&fixture, &latest);
    let snapshot = named.change("snapshot");
    assert_eq!(snapshot["views"][0]["selector"], "s1/review1", "{snapshot}");
    latest.line("1 unresolved");

    fixture.ok(&["resolve", "s1/t2", "fixed"]);
    let changed = named.change("changed");
    assert_eq!(changed["view"]["selector"], "s1/review1", "{changed}");
    latest.line("0 unresolved");
}

#[test]
fn a_thread_or_a_review_is_picked_on_a_terminal_as_a_space_is() {
    let fixture = reviewed();
    for (entity, shown) in [
        ("s1", "first"),
        ("s1/t1", "Postgres?"),
        ("s1/review1", "One rename"),
    ] {
        let refused = fixture.run(&["view", entity, "--pick"]);
        let refusal = String::from_utf8_lossy(&refused.stderr);
        assert!(!refused.status.success(), "{entity}");
        assert!(refusal.contains("--pick needs a terminal"), "{refusal}");

        let (picked, rows) = fixture.pick(&["view", entity, "--pick"], entity, "");
        assert!(picked.status.success(), "{}", printed(&picked));
        assert_eq!(rows.lines().count(), 1, "{rows}");
        let view = String::from_utf8_lossy(&picked.stdout);
        assert!(view.contains(shown), "{view}");
    }
}

#[test]
fn a_live_view_pages_only_the_section_of_one_entity() {
    let fixture = Fixture::new();
    fixture.add("first");
    for page in [["--limit", "5"], ["--after", "s1"]] {
        let refused = fixture.run(&[&["view", "s", "--live"], page.as_slice()].concat());
        let refusal = String::from_utf8_lossy(&refused.stderr);
        assert!(!refused.status.success());
        assert!(refusal.contains("--live shows every entity"), "{refusal}");
    }
}

#[test]
fn a_live_view_ends_once_the_reader_of_its_output_goes() {
    let fixture = Fixture::new();
    fixture.add("first");
    let mut live = (fixture.command())
        .args(["--json", "view", "s/name", "--live"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut snapshot = String::new();
    let mut stdout = BufReader::new(live.stdout.take().unwrap());
    stdout.read_line(&mut snapshot).unwrap();
    drop(stdout);
    let status = wait_for("the live view to end", || live.try_wait().unwrap());
    assert_eq!(status.code(), Some(141), "{snapshot}");
}

#[test]
fn a_terminal_shows_the_whole_live_view_again_after_a_change() {
    let fixture = Fixture::new();
    fixture.add("first");
    let (mut master, slave) = pty::open();
    let mut live = (fixture.command())
        .args(["--text", "view", "s/name", "--live"])
        .stdin(slave.try_clone().unwrap())
        .stdout(slave.try_clone().unwrap())
        .stderr(slave)
        .spawn()
        .unwrap();
    let mut printed = Vec::new();
    // What the terminal shows since it was cleared last, once it holds
    // every one of `names`.
    let mut screen = |names: &[&str]| -> String {
        wait_for("the live view on the terminal", || {
            let _ = master.read_to_end(&mut printed);
            let text = String::from_utf8_lossy(&printed);
            let (_, screen) = text.rsplit_once("\x1b[2J")?;
            (names.iter().all(|name| screen.contains(name))).then(|| screen.to_owned())
        })
    };
    let before = screen(&["first"]);
    assert!(!before.contains("second"), "{before}");
    fixture.add("second");
    let after = screen(&["first", "second"]);
    assert!(after.find("second") < after.find("first"), "{after}");
    live.kill().unwrap();
    live.wait().unwrap();
}
