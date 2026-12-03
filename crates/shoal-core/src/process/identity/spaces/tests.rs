use super::super::{
    marks::{Evidence, Observed},
    owners::Owners,
};
use super::*;
use crate::test_support::{
    Adopted, Detached, copy_test_binary, isolated_command, run_until_stopped_in, runs_until_stopped,
};

/// This test binary, which runs until stopped as [`runs_until_stopped`]
/// tells it to.
fn this_binary() -> PathBuf {
    std::env::current_exe().unwrap()
}

/// A workspace's directories under `root`, which hold no process yet.
fn workspace(root: &Path) -> Space {
    let worktree = root.join("worktree");
    let tmp_dir = root.join("tmp");
    std::fs::create_dir_all(&worktree).unwrap();
    std::fs::create_dir_all(&tmp_dir).unwrap();
    Space {
        id: "workspace-id".into(),
        directories: vec![worktree.clone(), tmp_dir],
        programs: Some(worktree),
    }
}

async fn untracked(space: &Space, tracked: Vec<Identity>) -> Vec<Untracked> {
    let mut found = (Inventories::default().survey(vec![space.clone()], tracked))
        .await
        .unwrap();
    found.remove(&space.id).unwrap()
}

/// Whether `found` lists `identity`, and as a leftover or not.
fn listed(found: &[Untracked], identity: &Identity) -> Option<bool> {
    found
        .iter()
        .find(|process| process.identity == *identity)
        .map(|process| process.leftover)
}

#[tokio::test]
async fn detached_processes_in_the_worktree_are_leftovers_and_attached_ones_are_not_found() {
    let root = tempfile::tempdir().unwrap();
    let space = workspace(root.path());
    let worktree = space.programs.clone().unwrap();
    let detached = Detached::start(&worktree, &root.path().join("pids")).await;
    let attached = isolated_command("sleep", &worktree)
        .arg("300")
        .spawn()
        .unwrap();
    let attached = super::super::capture(attached.id().unwrap())
        .unwrap()
        .unwrap();

    let found = untracked(&space, vec![]).await;

    assert_eq!(listed(&found, &detached.shell), Some(true), "{found:?}");
    assert_eq!(listed(&found, &detached.child), Some(true), "{found:?}");
    // A process a live parent keeps, such as a shell the user opened there,
    // is not the space's.
    assert_eq!(listed(&found, &attached), None, "{found:?}");
}

/// An orphan goes to its nearest ancestor that set `PR_SET_CHILD_SUBREAPER`,
/// such as `systemd --user`, instead of init.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn detached_processes_a_subreaper_adopted_are_leftovers() {
    let root = tempfile::tempdir().unwrap();
    let output = crate::test_support::isolated_test(
        root.path(),
        "process::identity::spaces::tests::surveys_as_a_subreaper",
    )
    .output()
    .await
    .unwrap();
    assert!(
        output.status.success(),
        "{}",
        crate::test_support::printed(&output)
    );
}

/// Adopt this helper's orphans, as a subreaper, and survey a detached shell.
#[cfg(target_os = "linux")]
#[tokio::test]
#[ignore = "helper process tests start"]
async fn surveys_as_a_subreaper() {
    // SAFETY: prctl only sets a flag of this process.
    assert_eq!(unsafe { libc::prctl(libc::PR_SET_CHILD_SUBREAPER, 1) }, 0);
    let root = tempfile::tempdir().unwrap();
    let space = workspace(root.path());
    let worktree = space.programs.clone().unwrap();
    let detached = Detached::start(&worktree, &root.path().join("pids")).await;
    assert_eq!(
        super::super::platform::parent(detached.shell.pid),
        Some(std::process::id())
    );

    let found = untracked(&space, vec![]).await;

    assert_eq!(listed(&found, &detached.shell), Some(true), "{found:?}");
    assert_eq!(listed(&found, &detached.child), Some(true), "{found:?}");
}

#[tokio::test]
async fn the_temporary_directory_and_programs_built_in_the_worktree_tie_detached_processes() {
    let root = tempfile::tempdir().unwrap();
    let space = workspace(root.path());
    let tmp_dir = space.directories[1].clone();
    let elsewhere = root.path().join("elsewhere");
    std::fs::create_dir(&elsewhere).unwrap();
    let built = space.programs.as_ref().unwrap().join("built");
    copy_test_binary(&built);

    let in_tmp = Adopted::start(&tmp_dir, "sleep 300", &[], &root.path().join("tmp-pid")).await;
    let running_built = Adopted::start(
        &elsewhere,
        &runs_until_stopped(&built),
        &[],
        &root.path().join("built-pid"),
    )
    .await;
    let unrelated = Adopted::start(&elsewhere, "sleep 300", &[], &root.path().join("pid")).await;

    let found = untracked(&space, vec![]).await;

    assert_eq!(listed(&found, &in_tmp.identity), Some(true), "{found:?}");
    assert_eq!(
        listed(&found, &running_built.identity),
        Some(true),
        "{found:?}"
    );
    assert_eq!(listed(&found, &unrelated.identity), None, "{found:?}");
}

#[tokio::test]
async fn the_identity_marker_finds_attached_processes_and_ties_detached_ones() {
    let root = tempfile::tempdir().unwrap();
    let space = workspace(root.path());
    let elsewhere = root.path().join("elsewhere");
    std::fs::create_dir(&elsewhere).unwrap();
    let marker = [(crate::env::SPACE, space.id.as_str())];
    let detached = Adopted::start(
        &elsewhere,
        &runs_until_stopped(&this_binary()),
        &marker,
        &root.path().join("pid"),
    )
    .await;
    let attached = run_until_stopped_in(&elsewhere)
        .envs(marker)
        .spawn()
        .unwrap();
    let attached = super::super::capture(attached.id().unwrap())
        .unwrap()
        .unwrap();

    let found = untracked(&space, vec![]).await;

    assert_eq!(listed(&found, &detached.identity), Some(true), "{found:?}");
    assert_eq!(listed(&found, &attached), Some(false), "{found:?}");
}

#[tokio::test]
async fn a_leftover_includes_what_it_started_anywhere() {
    let root = tempfile::tempdir().unwrap();
    let space = workspace(root.path());
    let worktree = space.programs.clone().unwrap();
    let pids = root.path().join("pids");
    // The shell runs in the worktree; its child moved out of it.
    let script = format!(
        "sh -c '(cd / && exec sleep 300) & echo $$ $! > {pids}.tmp; mv {pids}.tmp {pids}; wait' \
         >/dev/null 2>&1 &",
        pids = pids.display()
    );
    let status = isolated_command("sh", &worktree)
        .args(["-c", &script])
        .status()
        .await
        .unwrap();
    assert!(status.success());
    let detached = Detached::recorded(&pids).await;

    let found = untracked(&space, vec![]).await;

    assert_eq!(listed(&found, &detached.shell), Some(true), "{found:?}");
    assert_eq!(listed(&found, &detached.child), Some(true), "{found:?}");
}

#[tokio::test]
async fn tracked_processes_their_descendants_and_their_ancestors_are_not_found() {
    let root = tempfile::tempdir().unwrap();
    let space = workspace(root.path());
    let worktree = space.programs.clone().unwrap();
    let detached = Detached::start(&worktree, &root.path().join("pids")).await;

    let found = untracked(&space, vec![detached.shell.clone()]).await;
    assert_eq!(listed(&found, &detached.shell), None, "{found:?}");
    assert_eq!(listed(&found, &detached.child), None, "{found:?}");

    let found = untracked(&space, vec![detached.child.clone()]).await;
    assert_eq!(listed(&found, &detached.shell), None, "{found:?}");
    assert_eq!(listed(&found, &detached.child), None, "{found:?}");
}

#[tokio::test]
async fn a_chat_finds_processes_by_its_marker_and_temporary_directory() {
    let root = tempfile::tempdir().unwrap();
    let tmp_dir = root.path().join("tmp");
    let elsewhere = root.path().join("elsewhere");
    std::fs::create_dir(&tmp_dir).unwrap();
    std::fs::create_dir(&elsewhere).unwrap();
    let chat = Space {
        id: "chat-id".into(),
        directories: vec![tmp_dir.clone()],
        programs: None,
    };
    let marker = [(crate::env::SPACE, "chat-id")];
    let marked = Adopted::start(
        &elsewhere,
        &runs_until_stopped(&this_binary()),
        &marker,
        &root.path().join("pid"),
    )
    .await;
    let in_tmp = Adopted::start(&tmp_dir, "sleep 300", &[], &root.path().join("tmp-pid")).await;

    let found = untracked(&chat, vec![]).await;

    assert_eq!(listed(&found, &marked.identity), Some(true), "{found:?}");
    assert_eq!(listed(&found, &in_tmp.identity), Some(true), "{found:?}");
}

/// The daemon runs the survey, which never lists it, and the hooks it runs
/// carry a workspace's identity; its other children do not stay its.
#[tokio::test]
async fn hooks_the_surveying_process_runs_are_not_found() {
    let root = tempfile::tempdir().unwrap();
    let space = workspace(root.path());
    let start = |hook: bool| {
        let mut command = run_until_stopped_in(root.path());
        command.env(crate::env::SPACE, &space.id);
        if hook {
            command.env(crate::env::HOOK, "post_setup");
        }
        command.spawn().unwrap()
    };
    let (hook, other) = (start(true), start(false));
    let capture = |pid| super::super::capture(pid).unwrap().unwrap();
    let (hook, other) = (
        (capture(hook.id().unwrap()), hook),
        (capture(other.id().unwrap()), other),
    );
    let surveying = capture(std::process::id());

    let found = untracked(&space, vec![]).await;
    assert_eq!(listed(&found, &hook.0), Some(false), "{found:?}");
    let found = untracked(&space, vec![surveying]).await;
    assert_eq!(listed(&found, &hook.0), None, "{found:?}");
    assert_eq!(listed(&found, &other.0), Some(false), "{found:?}");
}

/// A process the inventory lists with `evidence`, started by `parent`.
fn listed_process(pid: u32, parent: u32, evidence: Evidence) -> (u32, Observed) {
    let lineage = Lineage {
        identity: Identity {
            pid,
            birth: format!("1:{pid}"),
            unique: None,
        },
        unique: None,
        parent: None,
        parent_pid: parent,
        adopted: false,
    };
    (pid, Observed { lineage, evidence })
}

/// The evidence of an environment carrying `marks`.
fn carrying(marks: Marks) -> Evidence {
    Evidence::Marked(marks)
}

/// A space tied to its processes by its identity alone.
fn identified(id: &str) -> Space {
    Space {
        id: id.into(),
        directories: Vec::new(),
        programs: None,
    }
}

/// The PIDs a survey of `inventory` with `tracked` finds for `space`.
fn found_in(inventory: &Inventory, tracked: &[Identity], space: &Space) -> Vec<u32> {
    Survey::of(inventory, tracked)
        .untracked(space)
        .iter()
        .map(|process| process.identity.pid)
        .collect()
}

/// A setuid program, such as an agent's `sudo -u`, runs as another user, so
/// it is never found itself, but what it starts as this user still descends
/// from the agent that started it.
#[test]
fn ancestry_passes_through_setuid_programs() {
    let marked = || {
        carrying(Marks {
            space: Some("workspace-id".into()),
            ..Marks::default()
        })
    };
    let (agent, sudo, child) = (1_000_000, 1_000_001, 1_000_002);
    let owners = Owners::default();
    let inventory = Inventory {
        observed: HashMap::from([
            listed_process(agent, 1, marked()),
            listed_process(sudo, agent, Evidence::Elevated),
            listed_process(child, sudo, marked()),
        ]),
        ..Inventory::new(&owners)
    };
    let space = identified("workspace-id");
    let tracked = inventory.observed[&agent].lineage.identity.clone();

    assert!(found_in(&inventory, &[tracked], &space).is_empty());
    let found = found_in(&inventory, &[], &space);
    assert!(found.contains(&child), "{found:?}");
    assert!(!found.contains(&sudo), "{found:?}");
}

/// What a space's command left in the scope of its work is the space's,
/// wherever it works and whatever its environment, while what the command
/// still runs there is its own.
#[test]
fn the_scope_of_a_spaces_work_ties_what_its_command_left_there() {
    let (agent, tool, left, other) = (1_000_010, 1_000_011, 1_000_012, 1_000_013);
    let owners = Owners::default();
    let adopted = |pid| {
        let (pid, mut observed) = listed_process(pid, 1, Evidence::Unmarked);
        observed.lineage.adopted = true;
        (pid, observed)
    };
    let inventory = Inventory {
        observed: HashMap::from([
            listed_process(agent, 1, Evidence::Unmarked),
            listed_process(tool, agent, Evidence::Unmarked),
            adopted(left),
            adopted(other),
        ]),
        ..Inventory::new(&owners)
    };
    let tracked = inventory.observed[&agent].lineage.identity.clone();
    let mut survey = Survey::of(&inventory, &[tracked]);
    survey.scopes = HashMap::from([agent, tool, left].map(|pid| (pid, "workspace-id".to_owned())));
    survey.scopes.insert(other, "other-id".to_owned());

    let found: Vec<_> = (survey.untracked(&identified("workspace-id")).into_iter())
        .map(|process| (process.identity.pid, process.leftover))
        .collect();
    assert_eq!(found, [(left, true)]);
}
