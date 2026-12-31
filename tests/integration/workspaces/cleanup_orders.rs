//! `shoal rm` beside the daemon's own cleanup of the same space, in each
//! order the two can come. A held `git worktree remove` fixes the order.
use super::*;

/// Holds `git worktree remove` of the worktree `$HOME/held-removal/path`
/// names until the test releases it. It fails once a waiting test would have
/// given up, so a test that hangs never passes for a finished removal.
const HOLDING_GIT: &str = r#"#!/bin/sh
gate=$HOME/held-removal
removes=
last=
for arg; do
    [ "$last $arg" = "worktree remove" ] && removes=1
    last=$arg
done
if [ -n "$removes" ] && [ "$last" = "$(cat "$gate/path")" ]; then
    touch "$gate/holds"
    waited=0
    while [ ! -e "$gate/released" ]; do
        [ "$waited" -lt 1800 ] || { echo "the held removal was never released" >&2; exit 1; }
        sleep 0.1
        waited=$((waited + 1))
    done
fi
exec "$gate/git" "$@"
"#;

/// Dropping it releases the removal, so a failing test leaves none waiting.
struct HeldRemoval {
    gate: PathBuf,
}

impl HeldRemoval {
    fn of(fixture: &Fixture, workspace: &Value) -> Self {
        let gate = fixture.root.path().join("held-removal");
        fs::create_dir(&gate).unwrap();
        fs::write(gate.join("path"), workspace["path"].as_str().unwrap()).unwrap();
        link_runner_program(&gate, "git");
        install_test_script(fixture.root.path().join("bin/git"), HOLDING_GIT);
        Self { gate }
    }

    fn wait_reached(&self) {
        wait_until("the cleanup to reach the held removal", || {
            self.gate.join("holds").exists()
        });
    }
}

impl Drop for HeldRemoval {
    fn drop(&mut self) {
        let _ = fs::write(self.gate.join("released"), "");
    }
}

/// Holds the daemon's sweep, which takes one space at a time, at a done
/// workspace of another repository, whose Git gate no other removal needs.
struct HeldSweep {
    removal: HeldRemoval,
    space: String,
}

impl HeldSweep {
    fn start(fixture: &Fixture) -> Self {
        let other = repository_with(fixture.root.path(), "other", &[("tracked", "other\n")]);
        fixture.ok(&["repo", "add", other.to_str().unwrap()]);
        let blocking = fixture.started(&["other", "--branch", "blocking"]);
        let removal = HeldRemoval::of(fixture, &blocking);
        let space = blocking["id"].as_str().unwrap().to_owned();
        fixture.ok(&["done", &space]);
        removal.wait_reached();
        Self { removal, space }
    }

    fn assert_holds(&self, fixture: &Fixture) {
        assert_eq!(fixture.space(&self.space)["state"], "removing");
    }

    fn release(self, fixture: &Fixture) {
        drop(self.removal);
        fixture.wait_space_removed(&self.space);
    }
}

/// What makes the daemon's cleanup due for the target.
#[derive(Clone, Copy)]
enum Due {
    DeletedWorktree,
    Done,
}

struct Target {
    fixture: Fixture,
    due: Due,
    id: String,
    path: PathBuf,
}

impl Target {
    fn new(due: Due) -> Self {
        let fixture = Fixture::with_config(Some("[resources.lock]\n"));
        let workspace = fixture.add("target");
        let id = workspace["id"].as_str().unwrap().to_owned();
        fixture.ok(&["acquire", "port", "web", "--space", &id]);
        fixture.ok(&["acquire", "resource", "lock", "--space", &id]);
        for kind in ["port", "resource"] {
            let leases = fixture.ok(&["leases", kind, "--all"]);
            assert!(leases.to_string().contains(&id), "{kind}: {leases}");
        }
        let path = PathBuf::from(workspace["path"].as_str().unwrap());
        if matches!(due, Due::DeletedWorktree) {
            // Cleanup deletes a kept branch that main has the commits of.
            commit_file(&path, "work", "work\n");
        }
        Self {
            fixture,
            due,
            id,
            path,
        }
    }

    fn hold_removal(&self) -> HeldRemoval {
        HeldRemoval::of(&self.fixture, &self.fixture.space(&self.id))
    }

    fn make_due(&self) {
        match self.due {
            Due::DeletedWorktree => fs::remove_dir_all(&self.path).unwrap(),
            Due::Done => {
                self.fixture.ok(&["done", &self.id]);
            }
        }
    }

    /// Makes the target due and has the daemon sweep at once: completion
    /// wakes the sweep, and a starting daemon sweeps first. The worktree goes
    /// while no daemon runs, whose periodic sweep the restart would cut short.
    fn make_due_and_sweep(&mut self) {
        match self.due {
            Due::DeletedWorktree => {
                let path = &self.path;
                (self.fixture).restart_after(|| fs::remove_dir_all(path).unwrap());
            }
            Due::Done => self.make_due(),
        }
    }

    fn assert_due(&self) {
        let space = self.fixture.space(&self.id);
        assert_eq!(space["state"], "ready", "{space}");
        match self.due {
            Due::DeletedWorktree => assert!(!self.path.exists()),
            Due::Done => assert_eq!(space["completion"]["cleanup"], true, "{space}"),
        }
    }

    fn remove(&self) -> Output {
        self.fixture.run(&["rm", "--wait", &self.id])
    }

    fn assert_refused(&self, reasons: &[&str]) {
        let refused = self.remove();
        assert!(!refused.status.success(), "{}", printed(&refused));
        let error = String::from_utf8_lossy(&refused.stderr);
        assert!(
            reasons.iter().any(|reason| error.contains(reason)),
            "{error}"
        );
    }

    /// Cleanup alerts the user of what it removed, and `shoal rm` does not.
    /// The removal's cause names neither: a completion's is `manual` too.
    fn cleanup_announced(&self) -> bool {
        let alerts = self.fixture.ok(&["alert", "list"]);
        let mut alerts = alerts.as_array().unwrap().iter();
        alerts.any(|alert| alert["kind"] == "workspace_removed" && alert["space"] == "target")
    }

    fn assert_cleaned_up(&self) {
        self.assert_gone();
        wait_until("the alert of the cleanup", || self.cleanup_announced());
    }

    /// The daemon's cleanup and `shoal rm` leave the same behind.
    fn assert_gone(&self) {
        let removed = self.fixture.wait_space_removed(&self.id);
        let cause = match self.due {
            Due::DeletedWorktree => "missing_directory",
            Due::Done => "manual",
        };
        assert_eq!(removed["cause"], cause, "{removed}");
        assert!(!self.path.exists());
        let repo = &self.fixture.repo;
        let worktrees = git(repo, &["worktree", "list", "--porcelain"]);
        assert!(
            !worktrees.contains(self.path.to_str().unwrap()),
            "{worktrees}"
        );
        for kind in ["port", "resource"] {
            let leases = self.fixture.ok(&["leases", kind, "--all"]);
            assert!(!leases.to_string().contains(&self.id), "{kind}: {leases}");
        }
        let branch = git(repo, &["branch", "--list", "target"]);
        // A deleted worktree cannot show what its branch still holds.
        let kept = matches!(self.due, Due::DeletedWorktree);
        assert_eq!(!branch.is_empty(), kept, "{branch}");
    }
}

fn rm_goes_before_a_pending_cleanup(due: Due) {
    let target = Target::new(due);
    let sweep = HeldSweep::start(&target.fixture);
    target.make_due();
    target.assert_due();
    let removed = target.remove();
    assert!(removed.status.success(), "{}", printed(&removed));
    target.assert_gone();
    sweep.assert_holds(&target.fixture);
    sweep.release(&target.fixture);
    assert!(!target.cleanup_announced());
}

fn rm_is_refused_during_a_cleanup_that_then_finishes(due: Due) {
    let mut target = Target::new(due);
    let removal = target.hold_removal();
    target.make_due_and_sweep();
    removal.wait_reached();
    assert_eq!(target.fixture.space(&target.id)["state"], "removing");
    target.assert_refused(&["being removed"]);
    assert_eq!(target.fixture.space(&target.id)["state"], "removing");
    drop(removal);
    target.assert_cleaned_up();
}

fn rm_is_refused_after_a_finished_cleanup(due: Due) {
    let mut target = Target::new(due);
    target.make_due_and_sweep();
    target.fixture.wait_space_removed(&target.id);
    target.assert_refused(&["was removed", "no longer exists"]);
    target.assert_cleaned_up();
}

#[test]
fn rm_goes_before_the_pending_cleanup_of_a_deleted_worktree() {
    rm_goes_before_a_pending_cleanup(Due::DeletedWorktree);
}

#[test]
fn rm_goes_before_the_pending_cleanup_of_a_done_workspace() {
    rm_goes_before_a_pending_cleanup(Due::Done);
}

#[test]
fn rm_is_refused_while_cleanup_takes_a_deleted_worktree() {
    rm_is_refused_during_a_cleanup_that_then_finishes(Due::DeletedWorktree);
}

#[test]
fn rm_is_refused_while_cleanup_takes_a_done_workspace() {
    rm_is_refused_during_a_cleanup_that_then_finishes(Due::Done);
}

#[test]
fn rm_is_refused_once_cleanup_took_a_deleted_worktree() {
    rm_is_refused_after_a_finished_cleanup(Due::DeletedWorktree);
}

#[test]
fn rm_is_refused_once_cleanup_took_a_done_workspace() {
    rm_is_refused_after_a_finished_cleanup(Due::Done);
}
