use super::attribution::{Attribution, Inventory};
use super::marks::{
    Evidence, Marker, Marks, Observed, Visibility, observe_with, visibility, visibility_with,
};
use super::platform::parent;
use super::*;
use crate::test_support::stalls::{HANG_LIMIT, HangGuard, guard};
use rustix::process::{WaitId, WaitIdOptions};
use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::processes::UniqueId;
use std::collections::HashMap;

#[test]
fn a_process_runs_as_its_effective_user_else_elevated_from_its_real_one() {
    let user = 1000;

    assert_eq!(Runs::of(user, user, user), Some(Runs::AsUser));
    assert_eq!(Runs::of(user, user, 0), Some(Runs::AsUser));
    assert_eq!(Runs::of(user, 0, user), Some(Runs::Elevated));
    assert_eq!(Runs::of(user, 0, 0), None);
    assert_eq!(Runs::of(user, 1001, 1002), None);
}

#[test]
fn lineage_follows_unique_ids_through_exited_parents_only_to_the_root() {
    let process = |pid, unique, parent| Lineage {
        identity: Identity {
            pid,
            birth: pid.to_string(),
            unique: None,
        },
        unique: Some(unique),
        parent: Some(parent),
        parent_pid: 1,
        adopted: false,
    };
    // 10 has exited; 11 descends from it and 13 from 11, while 12 is
    // another branch whose parent 9 is no descendant of 10.
    let found = lineage_descendants(
        10,
        vec![process(13, 13, 11), process(12, 12, 9), process(11, 11, 10)],
        |_| Ok(false),
    )
    .unwrap();
    let pids: Vec<_> = found.iter().map(|identity| identity.pid).collect();
    assert_eq!(pids, [11, 13]);
    // 11 left the execution, as a demo does, so 13 below it is not found.
    let found = lineage_descendants(
        10,
        vec![
            process(13, 13, 11),
            process(14, 14, 10),
            process(11, 11, 10),
        ],
        |identity| Ok(identity.pid == 11),
    )
    .unwrap();
    let pids: Vec<_> = found.iter().map(|identity| identity.pid).collect();
    assert_eq!(pids, [14]);
}

#[test]
fn lineage_follows_every_root_through_exited_parents() {
    let process = |pid, unique, parent| Lineage {
        identity: Identity {
            pid,
            birth: pid.to_string(),
            unique: None,
        },
        unique: Some(unique),
        parent: Some(parent),
        parent_pid: 1,
        adopted: false,
    };
    // 10 and 20 have exited; 21 descends from 20 alone, and 9 from neither.
    let found = descendants_of(
        HashSet::from([10, 20]),
        vec![process(11, 11, 10), process(21, 21, 20), process(9, 9, 8)],
        |_| Ok(false),
    )
    .unwrap();
    let pids: Vec<_> = found.iter().map(|identity| identity.pid).collect();
    assert_eq!(pids, [11, 21]);
}

#[test]
fn a_unique_id_recorded_in_another_boot_roots_no_lineage() -> Result<()> {
    let this = capture(std::process::id())?.context("identify this process")?;
    assert_eq!(
        this.lineage_root(),
        this.unique.as_ref().map(|unique| unique.id)
    );
    let earlier = Identity {
        unique: Some(UniqueId {
            boot: "an earlier boot".into(),
            id: 1,
        }),
        ..this
    };
    assert_eq!(earlier.lineage_root(), None);
    Ok(())
}

#[test]
fn only_a_process_recorded_in_another_boot_is_of_an_earlier_one() -> Result<()> {
    let this = capture(std::process::id())?.context("identify this process")?;
    assert!(!this.of_earlier_boot());
    assert!(
        this.clone()
            .recorded_in("an-earlier-boot")
            .of_earlier_boot()
    );
    let unnamed = Identity {
        pid: this.pid,
        birth: "1".into(),
        unique: None,
    };
    assert!(!unnamed.of_earlier_boot());
    Ok(())
}

/// A group member whose parent exited, with a child that left the group,
/// while the leader lives.
#[tokio::test]
async fn children_of_an_orphaned_group_member_are_owned_with_a_live_leader() -> Result<()> {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
    let script =
        r#"( sh -c 'perl -e "setpgrp(0,0); \$| = 1; print qq(\$\$\n); sleep 30"; :' & ); read _"#;
    let mut leader = tokio::process::Command::new("sh")
        .args(["-c", script])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .process_group(0)
        .kill_on_drop(true)
        .spawn()?;
    let identity = capture(leader.id().context("leader PID")?)?.context("leader")?;
    let mut stdout = tokio::io::BufReader::new(leader.stdout.take().context("stdout")?);
    let mut line = String::new();
    stdout.read_line(&mut line).await?;
    let child = capture(line.trim().parse()?)?.context("child outside the group")?;
    let member = parent(child.pid).context("orphaned group member")?;
    while parent(member).and_then(parent) == Some(identity.pid) {
        tokio::task::yield_now().await;
    }
    let (owned, _) = related(
        Some(&identity),
        Some(identity.pid),
        Some(&ExecutionId::from("execution")),
        &AgentTrees::default(),
        None,
    )
    .await?;
    signal(&child, Signal::KILL)?;
    leader.stdin.take().context("stdin")?.shutdown().await?;
    assert!(owned.contains(&child), "{owned:?}");
    Ok(())
}

/// Another execution's wrapper that a live leader started, as a scoped
/// caller starts an agent in its terminal, with the agent it runs.
#[tokio::test]
async fn a_foreign_wrapper_and_its_agent_are_not_the_leaders() -> Result<()> {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
    let script = r#"sh -c 'sleep 30; :' & echo $!; read _"#;
    let mut leader = tokio::process::Command::new("sh")
        .args(["-c", script])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .process_group(0)
        .kill_on_drop(true)
        .spawn()?;
    let identity = capture(leader.id().context("leader PID")?)?.context("leader")?;
    let mut stdout = tokio::io::BufReader::new(leader.stdout.take().context("stdout")?);
    let mut line = String::new();
    stdout.read_line(&mut line).await?;
    let wrapper = capture(line.trim().parse()?)?.context("foreign wrapper")?;
    let agent = loop {
        let rows = list_same_user()?;
        let child = rows.iter().find(|(_, _, parent)| *parent == wrapper.pid);
        if let Some((pid, _, _)) = child {
            break capture(*pid)?.context("foreign agent")?;
        }
        tokio::task::yield_now().await;
    };
    let execution = ExecutionId::from("execution");
    let (owned, _) = related(
        Some(&identity),
        Some(identity.pid),
        Some(&execution),
        &AgentTrees::of(std::slice::from_ref(&wrapper)).await?,
        None,
    )
    .await?;
    signal(&agent, Signal::KILL)?;
    leader.stdin.take().context("stdin")?.shutdown().await?;
    assert!(owned.contains(&identity), "{owned:?}");
    assert!(!owned.contains(&wrapper), "{owned:?}");
    assert!(!owned.contains(&agent), "{owned:?}");
    Ok(())
}

#[test]
fn identity_equality_ignores_a_missing_unique_id() {
    let recorded = Identity {
        pid: 7,
        birth: "1:2".into(),
        unique: None,
    };
    let captured = Identity {
        unique: Some(UniqueId {
            boot: "boot".into(),
            id: 42,
        }),
        ..recorded.clone()
    };
    assert_eq!(recorded, captured);
    let stored: Identity = serde_json::from_str(r#"{"pid":7,"birth":"1:2"}"#).unwrap();
    assert_eq!(stored.unique, None);
}

/// A command that started a background job and exited: launchd adopts
/// the job, whose recorded lineage still leads to the command.
#[cfg(target_os = "macos")]
#[tokio::test]
async fn an_exited_commands_background_job_is_owned_through_its_lineage() -> Result<()> {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
    let mut command = tokio::process::Command::new("sh")
        .args(["-c", "sleep 30 & echo $!; read _"])
        // The job inherits the marker, as a tracked command's jobs do.
        .env(crate::env::EXECUTION_ID, "execution")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .process_group(0)
        .kill_on_drop(true)
        .spawn()?;
    let identity = capture(command.id().context("command PID")?)?.context("command")?;
    let mut stdout = tokio::io::BufReader::new(command.stdout.take().context("stdout")?);
    let mut line = String::new();
    stdout.read_line(&mut line).await?;
    let job = capture(line.trim().parse()?)?.context("background job")?;
    // Replacing its image after launchd adopts it would end its lineage.
    while executable(job.pid).as_deref() != Some(std::path::Path::new("/bin/sleep")) {
        tokio::task::yield_now().await;
    }
    command.stdin.take().context("stdin")?.shutdown().await?;
    command.wait().await?;
    let (owned, candidates) = related(
        Some(&identity),
        Some(identity.pid),
        Some(&ExecutionId::from("execution")),
        &AgentTrees::default(),
        None,
    )
    .await?;
    signal(&job, Signal::KILL)?;
    assert!(owned.contains(&job), "{owned:?}");
    assert!(!candidates.contains(&job), "{candidates:?}");
    Ok(())
}

/// A process born in PID order, as the parents below precede children.
pub(super) fn observed(
    pid: u32,
    parent: u32,
    adopted: bool,
    evidence: Evidence,
) -> (u32, Observed) {
    let identity = Identity {
        pid,
        birth: format!("1:{pid}"),
        unique: None,
    };
    let lineage = Lineage {
        identity,
        unique: None,
        parent: None,
        parent_pid: parent,
        adopted,
    };
    (pid, Observed { lineage, evidence })
}

pub(super) fn unique(
    (pid, mut process): (u32, Observed),
    unique: u64,
    parent: u64,
) -> (u32, Observed) {
    process.lineage.unique = Some(unique);
    process.lineage.parent = Some(parent);
    (pid, process)
}

fn marked(execution: &str) -> Evidence {
    Evidence::Marked(Marks {
        execution: Some(execution.into()),
        ..Marks::default()
    })
}

pub(super) fn inventory<const N: usize>(
    owners: &owners::Owners,
    observed: [(u32, Observed); N],
) -> Inventory<'_> {
    Inventory {
        observed: HashMap::from(observed),
        ..Inventory::new(owners)
    }
}

fn describe(attribution: Attribution) -> String {
    match attribution {
        Attribution::Owned(marks) => format!(
            "owned by {}",
            marks.execution.map(String::from).unwrap_or_default()
        ),
        Attribution::Foreign => "foreign".into(),
        Attribution::Remembered(owners::Evidence {
            told: owners::Told::Owner(marks),
            ..
        }) => format!(
            "owned by {}",
            marks.execution.map(String::from).unwrap_or_default()
        ),
        Attribution::Remembered(_) => "foreign".into(),
        Attribution::Unknown(head) => format!("unknown under {}", head.pid),
    }
}

#[test]
fn a_hidden_environment_takes_the_attribution_of_the_nearest_ancestor_that_tells() -> Result<()> {
    use Evidence::{Hidden, Unmarked};
    // A live parent the inventory missed, which `cat` keeps until its stdin closes.
    let mut unlisted = std::process::Command::new("cat")
        .stdin(std::process::Stdio::piped())
        .spawn()?;
    let owners = owners::Owners::default();
    let inventory = inventory(
        &owners,
        [
            observed(10, 9, false, marked("execution")),
            observed(11, 10, false, Hidden),
            observed(12, 11, false, Hidden),
            observed(20, 1, false, Unmarked),
            observed(21, 20, false, Hidden),
            observed(31, 1, true, Hidden),
            observed(32, 31, false, Hidden),
            observed(30, 1, false, Hidden),
            // A shell whose listed parent exited before it was observed.
            // Above every system's highest PID, so no process has it.
            observed(41, 4_194_305, false, Hidden),
            // A shell whose parent exited and left its PID to a later
            // marked process.
            observed(51, 60, false, Hidden),
            observed(60, 9, false, marked("execution")),
            observed(u32::MAX >> 1, unlisted.id(), false, Hidden),
        ],
    );
    let mut attributions = HashMap::new();
    let mut resolve = |pid| describe(inventory.resolve(pid, &mut attributions));
    assert_eq!(resolve(12), "owned by execution");
    assert_eq!(resolve(11), "owned by execution");
    assert_eq!(resolve(21), "foreign");
    assert_eq!(resolve(32), "unknown under 31");
    assert_eq!(resolve(30), "foreign");
    assert_eq!(resolve(41), "unknown under 41");
    assert_eq!(resolve(51), "unknown under 51");
    assert_eq!(resolve(60), "owned by execution");
    let missed = resolve(u32::MAX >> 1);
    drop(unlisted.stdin.take());
    unlisted.wait()?;
    assert_eq!(missed, format!("unknown under {}", u32::MAX >> 1));
    Ok(())
}

#[test]
fn an_orphan_takes_the_owner_remembered_for_it_or_its_exited_parent() -> Result<()> {
    use Evidence::Hidden;
    let owners = owners::Owners::default();
    let ids = HashSet::from(["execution".to_owned()]);
    inventory(
        &owners,
        [
            unique(observed(10, 9, false, marked("execution")), 100, 90),
            unique(observed(11, 10, false, Hidden), 101, 100),
            unique(observed(12, 11, false, Hidden), 102, 101),
        ],
    )
    .attribute(Marker::Execution, &ids)?;
    let later = inventory(
        &owners,
        [
            unique(observed(12, 1, true, Hidden), 102, 101),
            unique(observed(13, 1, true, Hidden), 103, 101),
            unique(observed(14, 1, true, Hidden), 104, 999),
        ],
    );
    let mut attributions = HashMap::new();
    let mut resolve = |pid| describe(later.resolve(pid, &mut attributions));
    assert_eq!(resolve(12), "owned by execution");
    assert_eq!(resolve(13), "owned by execution");
    assert_eq!(resolve(14), "unknown under 14");
    Ok(())
}

#[test]
fn owners_are_forgotten_once_no_live_process_names_them() -> Result<()> {
    use Evidence::Hidden;
    let owners = owners::Owners::default();
    let ids = HashSet::from(["execution".to_owned()]);
    inventory(
        &owners,
        [
            unique(observed(10, 9, false, marked("execution")), 100, 90),
            unique(observed(11, 10, false, Hidden), 101, 100),
            unique(observed(12, 11, false, Hidden), 102, 101),
        ],
    )
    .attribute(Marker::Execution, &ids)?;
    assert_eq!(owners.len(), 3);
    let adopted = || inventory(&owners, [unique(observed(12, 1, true, Hidden), 102, 101)]);
    adopted().attribute(Marker::Execution, &ids)?;
    assert!(owners.recall(100).is_some());
    adopted().attribute(Marker::Execution, &ids)?;
    assert_eq!(owners.len(), 2);
    assert!(owners.recall(100).is_none());
    inventory(&owners, []).attribute(Marker::Execution, &ids)?;
    inventory(&owners, []).attribute(Marker::Execution, &ids)?;
    assert_eq!(owners.len(), 0);
    Ok(())
}

#[test]
fn a_process_read_as_no_executions_keeps_no_remembered_owner() -> Result<()> {
    use Evidence::{Hidden, Unmarked};
    let owners = owners::Owners::default();
    let ids = HashSet::from(["execution".to_owned()]);
    let agent = || unique(observed(9, 8, false, marked("execution")), 90, 80);
    let child =
        |evidence, parent, adopted| unique(observed(10, parent, adopted, evidence), 100, 90);
    inventory(&owners, [agent(), child(Hidden, 9, false)]).attribute(Marker::Execution, &ids)?;
    // It replaced its image with a program started without the marker...
    inventory(&owners, [agent(), child(Unmarked, 9, false)]).attribute(Marker::Execution, &ids)?;
    // ...then with a hidden one while the agent still lives...
    let hidden = inventory(&owners, [agent(), child(Hidden, 9, false)]);
    assert_eq!(describe(hidden.resolve(10, &mut HashMap::new())), "foreign");
    hidden.attribute(Marker::Execution, &ids)?;
    // ...and launchd adopted it once the agent exited, whose owner is still
    // remembered.
    let later = inventory(&owners, [child(Hidden, 1, true)]);
    assert_eq!(describe(later.resolve(10, &mut HashMap::new())), "foreign");
    Ok(())
}

#[test]
fn a_parent_that_forked_and_exited_between_listing_and_reading_stays_remembered() -> Result<()> {
    use Evidence::Hidden;
    let owners = owners::Owners::default();
    let ids = HashSet::from(["execution".to_owned()]);
    inventory(
        &owners,
        [unique(observed(10, 9, false, marked("execution")), 100, 90)],
    )
    .attribute(Marker::Execution, &ids)?;
    // Listed, then forked a job and exited before it was read; the job was
    // born after the listing.
    inventory(&owners, []).attribute(Marker::Execution, &ids)?;
    let next = inventory(&owners, [unique(observed(11, 1, true, Hidden), 101, 100)]);
    assert_eq!(
        describe(next.resolve(11, &mut HashMap::new())),
        "owned by execution"
    );
    Ok(())
}

#[test]
fn a_live_parent_is_judged_by_its_reading_not_its_remembered_owner() -> Result<()> {
    use Evidence::{Unmarked, Unreadable};
    let owners = owners::Owners::default();
    let ids = HashSet::from(["execution".to_owned()]);
    inventory(
        &owners,
        [unique(observed(10, 9, false, marked("execution")), 100, 90)],
    )
    .attribute(Marker::Execution, &ids)?;
    let later = inventory(
        &owners,
        [
            unique(observed(10, 9, false, Unmarked), 100, 90),
            unique(observed(11, 10, false, Unreadable), 101, 100),
        ],
    );
    assert_eq!(
        describe(later.resolve(11, &mut HashMap::new())),
        "unknown under 11"
    );
    Ok(())
}

/// An agent's job whose shell and agent were killed stays the agent's: the
/// daemon remembers who owned it from an inventory made while they lived.
#[tokio::test]
async fn a_job_stays_owned_after_its_shell_and_agent_exit() -> Result<()> {
    let id = ExecutionId::generate();
    let mut agent = tokio::process::Command::new(std::env::current_exe()?)
        .args([
            "--exact",
            "process::identity::tests::marked_parent_of_a_shell_job",
            "--ignored",
            "--nocapture",
        ])
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env(crate::env::EXECUTION_ID, &id)
        .stdout(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()?;
    let stdout = agent.stdout.take().context("agent stdout")?;
    let mut lines = tokio::io::AsyncBufReadExt::lines(tokio::io::BufReader::new(stdout));
    let (shell, job) = loop {
        let line = lines.next_line().await?.context("the agent exited")?;
        if let Some((shell, job)) = line
            .split_once(' ')
            .and_then(|(shell, job)| Some((shell.parse().ok()?, job.parse().ok()?)))
        {
            break (shell, job);
        }
    };
    let shell = capture(shell)?.context("shell")?;
    let job = capture(job)?.context("job")?;
    let ids = HashSet::from([id.clone()]);
    let owned = |scan: &Scan| scan.processes.iter().any(|p| p.identity == job);
    let inventories = Inventories::default();

    let before = inventories.scan(ids.clone()).await?;
    agent.kill().await?;
    agent.wait().await?;
    signal(&shell, Signal::KILL)?;
    let guard = HangGuard::start(HANG_LIMIT);
    // Init or the subreaper above takes it once the shell's exit is seen.
    while lineage(job.pid)?.is_some_and(|lineage| lineage.parent_pid == shell.pid) {
        ensure!(!guard.expired(), "the job was never adopted");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let after = inventories.scan(ids).await;
    signal(&job, Signal::KILL)?;
    let after = after?;

    assert!(owned(&before));
    assert!(owned(&after));
    assert!(after.unreadable.iter().all(|u| u.identity != job));
    Ok(())
}

#[test]
#[ignore = "helper agent launched by ownership test"]
fn marked_parent_of_a_shell_job() {
    let mut shell = std::process::Command::new("/bin/sh")
        .args(["-c", "sleep 300 </dev/null & echo $$ $!; wait"])
        .spawn()
        .unwrap();
    shell.wait().unwrap();
}

/// A shell under a setuid program the user started, such as a terminal's
/// `login` or an agent's `sudo -u`, which runs as root yet accepts the user's
/// signals, takes the attribution of the setuid program's parent.
#[cfg(target_os = "macos")]
#[test]
fn a_hidden_environment_takes_its_attribution_through_a_setuid_parent() -> Result<()> {
    use super::marks::observe_elevated;
    use Evidence::{Hidden, Unmarked};
    // `top` runs setuid root like `login`; it samples until killed.
    let mut setuid = std::process::Command::new("/usr/bin/top")
        .args(["-l", "0", "-s", "60"])
        .stdout(std::process::Stdio::null())
        .spawn()?;
    let elevated = observe_elevated(setuid.id());
    setuid.kill()?;
    setuid.wait()?;
    let elevated = elevated?.context("observe the setuid program")?;
    ensure!(elevated.lineage.parent_pid == std::process::id());
    let shell = || {
        let (pid, mut shell) =
            observed(u32::MAX >> 1, elevated.lineage.identity.pid, false, Hidden);
        shell.lineage.identity.birth = format!("{}:0", u32::MAX);
        (pid, shell)
    };
    let owners = owners::Owners::default();
    let starter = |evidence| {
        inventory(
            &owners,
            [
                shell(),
                (
                    elevated.lineage.identity.pid,
                    Observed {
                        lineage: elevated.lineage.clone(),
                        evidence: Evidence::Elevated,
                    },
                ),
                observed(std::process::id(), 1, false, evidence),
            ],
        )
    };
    let resolve =
        |inventory: Inventory| describe(inventory.resolve(u32::MAX >> 1, &mut HashMap::new()));
    assert_eq!(resolve(starter(Unmarked)), "foreign");
    assert_eq!(resolve(starter(marked("execution"))), "owned by execution");
    let scan = starter(marked("execution"))
        .attribute(Marker::Execution, &HashSet::from(["execution".to_owned()]))?;
    assert!(scan.unreadable.is_empty());
    assert!(
        scan.processes
            .iter()
            .all(|owned| owned.identity.pid != elevated.lineage.identity.pid)
    );
    Ok(())
}

#[cfg(target_os = "macos")]
fn executable(pid: u32) -> Option<PathBuf> {
    let mut path = vec![0_u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    let len =
        unsafe { libc::proc_pidpath(pid as i32, path.as_mut_ptr().cast(), path.len() as u32) };
    path.truncate(usize::try_from(len).ok()?);
    Some(PathBuf::from(OsStr::from_bytes(&path)))
}

/// A shell's background job that launchd adopted, on a macOS that hides
/// a platform binary's environment.
#[cfg(target_os = "macos")]
#[tokio::test]
async fn an_adopted_job_with_a_hidden_environment_is_unreadable() -> Result<()> {
    let output = tokio::process::Command::new("sh")
        .args(["-c", "sleep 30 </dev/null >/dev/null 2>&1 & echo $!"])
        .output()
        .await?;
    let pid = std::str::from_utf8(&output.stdout)?.trim().parse()?;
    let job = capture(pid)?.context("background job")?;
    let deadline = std::time::Instant::now() + timing::PROCESS_SETTLE_TIMEOUT;
    let hidden = matches!(visibility(&job, deadline)?, Visibility::Empty)
        && platform::hides_environment(pid);
    // Its own memory, which no other test's inventory can tell about the job.
    let scan = super::Inventories::default()
        .scan_marked(
            Marker::Execution,
            HashSet::from(["unrelated-execution".to_owned()]),
        )
        .await;
    signal(&job, Signal::KILL)?;
    let unreadable = scan?.unreadable.iter().any(|u| u.identity == job);
    assert_eq!(unreadable, hidden);
    Ok(())
}

#[test]
fn exited_children_stay_unreaped_until_waited_for() -> Result<()> {
    let mut child = std::process::Command::new("sh")
        .args(["-c", "read line"])
        .env_clear()
        .stdin(std::process::Stdio::piped())
        .spawn()?;
    let observed = observe_unreaped_child(&mut child);
    // Close and reap even if an observation failed, without reaping during polling.
    drop(child.stdin.take());
    child.wait()?;
    let identity = observed?;
    assert!(!unreaped(&identity)?);
    Ok(())
}

fn observe_unreaped_child(child: &mut std::process::Child) -> Result<Identity> {
    let identity = capture(child.id())?.context("identify live child")?;
    ensure!(!unreaped(&identity)?, "live child reported as unreaped");
    drop(child.stdin.take());
    let guard = HangGuard::start(HANG_LIMIT);
    while !unreaped(&identity)? {
        ensure!(!guard.expired(), "child never exited");
        std::thread::sleep(Duration::from_millis(10));
    }
    ensure!(!alive(&identity)?, "exited child reported as alive");
    let changed = Identity {
        birth: "different-process".into(),
        ..identity.clone()
    };
    ensure!(
        !unreaped(&changed)?,
        "mismatched identity reported as unreaped"
    );
    // Workspace usage reads the time an exited child awaits its parent with.
    #[cfg(target_os = "linux")]
    ensure!(super::super::usage::read(identity.pid)?.is_some());
    Ok(identity)
}

#[test]
fn listings_show_live_processes_with_group_and_parent_but_no_zombies() -> Result<()> {
    use std::os::unix::process::CommandExt;
    let mut child = std::process::Command::new("sh")
        .args(["-c", "read line"])
        .stdin(std::process::Stdio::piped())
        .process_group(0)
        .spawn()?;
    let listed = list_unreaped_child(&mut child);
    drop(child.stdin.take());
    child.wait()?;
    let (live, own, exited) = listed?;
    let row = (child.id(), child.id(), std::process::id());
    assert!(live.contains(&row), "{live:?}");
    assert!(own.contains(&child.id()), "{own:?}");
    assert!(!own.contains(&std::process::id()), "{own:?}");
    assert!(!exited.contains(&row), "{exited:?}");
    Ok(())
}

#[expect(clippy::type_complexity, reason = "three listings a single test reads")]
fn list_unreaped_child(
    child: &mut std::process::Child,
) -> Result<(Vec<(u32, u32, u32)>, Vec<u32>, Vec<(u32, u32, u32)>)> {
    let identity = capture(child.id())?.context("identify live child")?;
    let live = list_same_user()?;
    let mut own = Vec::new();
    inventories::observe_all(|process| {
        if !matches!(process.evidence, Evidence::Elevated) {
            own.push(process.lineage.identity.pid);
        }
    })?;
    drop(child.stdin.take());
    let guard = HangGuard::start(HANG_LIMIT);
    while !unreaped(&identity)? {
        ensure!(!guard.expired(), "child never exited");
        std::thread::sleep(Duration::from_millis(10));
    }
    Ok((live, own, list_same_user()?))
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn stat_read_after_process_exit_is_not_an_inventory_failure() {
    use std::os::fd::AsRawFd;

    let mut child = tokio::process::Command::new("sleep")
        .arg("30")
        .env_clear()
        .env("SHOAL_TEST_PROCESS", "1")
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let pid = child.id().unwrap();
    let stat = std::fs::File::open(format!("/proc/{pid}/stat")).unwrap();
    assert!(capture(pid).unwrap().is_some());
    child.kill().await.unwrap();

    // Keep the proc inode open across exit to deterministically exercise
    // the race between opening stat and reading it during an inventory.
    let path = format!("/proc/self/fd/{}", stat.as_raw_fd());
    assert_eq!(
        std::fs::read_to_string(&path).unwrap_err().raw_os_error(),
        Some(Errno::SRCH.raw_os_error())
    );
    assert!(linux::read_process_stat(&path).unwrap().is_none());
    assert!(capture(pid).unwrap().is_none());
}

#[cfg(target_os = "linux")]
#[test]
fn a_process_named_with_invalid_utf8_is_listed_and_identified() -> Result<()> {
    let dir = tempfile::tempdir()?;
    // The kernel names a process after the file it executed.
    let program = dir.path().join(OsStr::from_bytes(b"sh\xff"));
    std::os::unix::fs::symlink("/bin/sh", &program)?;
    let mut child = std::process::Command::new(&program)
        .args(["-c", "read line"])
        .stdin(std::process::Stdio::piped())
        .spawn()?;
    let listed = list_same_user();
    let identity = capture(child.id());
    drop(child.stdin.take());
    child.wait()?;
    assert!(listed?.iter().any(|(pid, _, _)| *pid == child.id()));
    assert!(identity?.is_some());
    Ok(())
}

#[tokio::test]
async fn spawned_process_environment_is_visible_until_it_exits() {
    let mut child = crate::test_support::spawn_marked_child(
        crate::test_support::marked_child()
            .env_clear()
            .env("SHOAL_TEST_PROCESS", "1"),
    );
    let identity = capture(child.id().unwrap()).unwrap().unwrap();
    let deadline = std::time::Instant::now() + timing::PROCESS_SETTLE_TIMEOUT;
    let Visibility::Environment(environment) = visibility(&identity, deadline).unwrap() else {
        panic!("spawned process environment is not visible");
    };
    assert!(
        environment
            .iter()
            .any(|entry| entry == b"SHOAL_TEST_PROCESS=1")
    );
    child.kill().await.unwrap();
    assert!(matches!(
        visibility(&identity, deadline).unwrap(),
        Visibility::Gone
    ));
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn refusal_after_an_empty_read_waits_for_the_published_environment() {
    let mut child = tokio::process::Command::new("sleep")
        .arg("30")
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let identity = capture(child.id().unwrap()).unwrap().unwrap();
    // The order macOS reports while a spawned process execs.
    let mut reads = [
        Ok(vec![]),
        Err(anyhow::anyhow!("cannot inspect process environment")),
        Ok(vec![b"SHOAL_TEST_PROCESS=1".to_vec()]),
    ]
    .into_iter();
    let deadline = std::time::Instant::now() + timing::PROCESS_SETTLE_TIMEOUT;
    let visibility = visibility_with(&identity, deadline, |_| reads.next().unwrap()).unwrap();
    let Visibility::Environment(environment) = visibility else {
        panic!("published environment is not visible");
    };
    assert_eq!(environment, [b"SHOAL_TEST_PROCESS=1".to_vec()]);
    child.kill().await.unwrap();
}

#[test]
fn a_second_read_after_the_process_exited_is_not_its_environment() -> Result<()> {
    let mut child = std::process::Command::new("sleep").arg("30").spawn()?;
    let identity = capture(child.id())?.context("child")?;
    let mut reads = 0;
    let deadline = std::time::Instant::now() + timing::PROCESS_SETTLE_TIMEOUT;
    let visibility = visibility_with(&identity, deadline, |_| {
        reads += 1;
        if reads == 1 {
            return Ok(Vec::new());
        }
        // The process exits before the second read, which then reads
        // whatever process took over its PID.
        child.kill()?;
        child.wait()?;
        Ok(vec![b"SHOAL_EXECUTION_ID=replacement".to_vec()])
    });
    let _ = child.kill();
    let _ = child.wait();
    ensure!(matches!(visibility?, Visibility::Gone));
    Ok(())
}

/// A `cat` with an empty environment, which runs until its stdin closes. Linux
/// can refuse its environment while it execs, even after `spawn` returns, so
/// this waits for it to echo a byte.
fn running_cat_without_environment() -> Result<std::process::Child> {
    use std::io::{Read as _, Write as _};
    let mut child = std::process::Command::new("cat")
        .env_clear()
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()?;
    child.stdin.as_mut().context("stdin")?.write_all(b"\n")?;
    let stdout = child.stdout.as_mut().context("stdout")?;
    stdout.read_exact(&mut [0])?;
    Ok(child)
}

#[test]
fn a_process_that_exits_before_its_signature_is_checked_is_not_hidden() -> Result<()> {
    let mut child = running_cat_without_environment()?;
    let deadline = std::time::Instant::now() + timing::PROCESS_SETTLE_TIMEOUT;
    let mut exited = None;
    let observed = observe_with(child.id(), deadline, |_| {
        // It exits before the check, which then fails as for a hidden one.
        drop(child.stdin.take());
        exited = Some(child.wait());
        true
    });
    drop(child.stdin.take());
    let _ = child.wait();
    let observed = observed?;
    exited.context("the signature was never checked")??;
    ensure!(observed.is_none());
    Ok(())
}

#[tokio::test]
async fn settled_empty_environment_is_readable_and_has_no_execution_marker() -> Result<()> {
    let mut child = running_cat_without_environment()?;
    let identity = capture(child.id())?.context("child")?;
    let deadline = std::time::Instant::now() + timing::PROCESS_SETTLE_TIMEOUT;
    let visibility = visibility(&identity, deadline);
    let scan = Inventories::default()
        .scan(HashSet::from(["unrelated-execution".into()]))
        .await;
    drop(child.stdin.take());
    child.wait()?;
    assert!(matches!(visibility?, Visibility::Empty));
    let scan = scan?;
    assert!(scan.unreadable.iter().all(|u| u.identity != identity));
    assert!(scan.processes.iter().all(|p| p.identity != identity));
    Ok(())
}

#[tokio::test]
async fn discovers_marked_processes_and_rejects_changed_identity() {
    let id = ExecutionId::generate();
    let mut child = crate::test_support::spawn_marked_child(
        crate::test_support::marked_child().env(crate::env::EXECUTION_ID, &id),
    );
    let identity = capture(child.id().unwrap()).unwrap().unwrap();
    let inventory = Inventories::default()
        .scan(HashSet::from([id.clone()]))
        .await
        .unwrap();
    assert!(
        inventory
            .processes
            .iter()
            .any(|p| p.identity == identity && p.owner == id)
    );

    let changed = Identity {
        birth: "different-process".into(),
        ..identity.clone()
    };
    signal(&changed, Signal::KILL).unwrap();
    assert!(alive(&identity).unwrap());
    signal(&identity, Signal::KILL).unwrap();
    child.wait().await.unwrap();
    assert!(!alive(&identity).unwrap());
}

#[tokio::test]
async fn a_group_stays_alive_while_a_member_outlives_its_leader() -> Result<()> {
    use std::os::unix::process::CommandExt as _;
    let leader = std::process::Command::new("sh")
        .args(["-c", "sleep 30 >/dev/null & echo $!"])
        .env_clear()
        .process_group(0)
        .stdout(std::process::Stdio::piped())
        .spawn()?;
    let group = leader.id();
    let output = leader.wait_with_output()?;
    let member: u32 = String::from_utf8(output.stdout)?.trim().parse()?;
    let alive = group_alive(group).await;
    let member = crate::process::pid(member).context("the member's ID names a process")?;
    kill_process(member, Signal::KILL)?;
    assert!(alive?, "the member keeps the group alive");
    guard("the group's exit", group_exited(group)).await?;
    assert!(!group_alive(group).await?);
    Ok(())
}

#[tokio::test]
async fn an_unreaped_leader_does_not_keep_its_group_alive() -> Result<()> {
    use std::os::unix::process::CommandExt as _;
    let mut child = std::process::Command::new("sh")
        .args(["-c", "read line"])
        .env_clear()
        .process_group(0)
        .stdin(std::process::Stdio::piped())
        .spawn()?;
    let group = child.id();
    let alive = group_alive(group).await;
    let observed = observe_unreaped_child(&mut child);
    let exited = group_alive(group).await;
    child.wait()?;
    assert!(alive?, "the live leader keeps its group alive");
    observed?;
    assert!(!exited?, "the zombie leader does not");
    Ok(())
}

#[test]
fn children_include_those_that_exited_unreaped() -> Result<()> {
    let mut running = std::process::Command::new("sleep").arg("60").spawn()?;
    let mut exited = std::process::Command::new("true").spawn()?;
    let pid = crate::process::pid(exited.id()).context("the child's ID names a process")?;
    rustix::process::waitid(
        WaitId::Pid(pid),
        WaitIdOptions::EXITED | WaitIdOptions::NOWAIT,
    )
    .context("wait for the child")?;
    let listed = children();
    running.kill()?;
    running.wait()?;
    exited.wait()?;
    let listed = listed?;
    assert!(
        listed.contains(&running.id()),
        "running child missing from {listed:?}"
    );
    assert!(
        listed.contains(&exited.id()),
        "exited child missing from {listed:?}"
    );
    Ok(())
}

#[test]
fn nul_separated_entries_are_those_a_split_at_each_nul_gives() {
    for record in [&b"HOME=/h\0\0A=\0tail"[..], b"A=1\0", b"", b"\0"] {
        let split: Vec<&[u8]> = record.split(|byte| *byte == 0).collect();
        assert_eq!(nul_separated(record).collect::<Vec<_>>(), split);
    }
}

#[test]
fn a_tree_lists_each_process_after_its_parent() {
    // Rows as `(pid, group, parent)`, children listed before their parents.
    let rows = [(7, 1, 5), (5, 1, 3), (6, 1, 3), (3, 1, 1), (9, 9, 2)];
    let order = top_down(3, &rows);
    assert_eq!(order.len(), 4, "{order:?}");
    let at = |pid| order.iter().position(|&listed| listed == pid);
    assert_eq!(at(3), Some(0), "{order:?}");
    assert!(at(5) < at(7) && at(6).is_some(), "{order:?}");
    assert_eq!(at(9), None, "{order:?}");
}

#[cfg(target_os = "linux")]
#[test]
fn a_process_counts_as_a_terminal_server_by_the_program_it_runs() {
    use std::io::BufRead as _;

    let dir = tempfile::tempdir().unwrap();
    let server = dir.path().join("zmx");
    std::fs::copy("/bin/sh", &server).unwrap();
    let mut spawned = [server.as_path(), std::path::Path::new("/bin/sh")].map(|program| {
        std::process::Command::new(program)
            .args(["-c", "echo running; read line"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap()
    });
    let served = spawned.each_mut().map(|child| {
        // Linux lets `spawn` return just before the child stops showing this
        // test's program as its own. Only the new program writes the line.
        let mut said = String::new();
        std::io::BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut said)
            .unwrap();
        assert_eq!(said, "running\n");
        let process = capture(child.id()).unwrap().unwrap();
        runs_terminal_server(&process)
    });
    for child in &mut spawned {
        child.kill().unwrap();
        child.wait().unwrap();
    }
    assert_eq!(served, [true, false]);
}
