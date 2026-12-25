use super::*;
use crate::process::locks::Contended;
use shoal_schedule::dependencies::Run;

fn identity(pid: u32) -> identity::Identity {
    identity::Identity {
        pid,
        birth: format!("born {pid}"),
        unique: None,
    }
}

fn owned(processes: &[(&str, u32)]) -> Vec<(Command, identity::Identity)> {
    (processes.iter())
        .map(|(command, pid)| ((*command).into(), identity(*pid)))
        .collect()
}

fn contended(holders: &[u32], waiters: &[u32]) -> Contended {
    Contended {
        device: "00:26".into(),
        inode: 259,
        holders: holders.to_vec(),
        waiters: waiters.to_vec(),
    }
}

fn pairs(sightings: &[Sighting]) -> Vec<(&str, &str)> {
    (sightings.iter())
        .map(|sighting| (sighting.waiter.as_str(), sighting.holder.as_str()))
        .collect()
}

#[test]
fn a_command_blocked_on_another_s_lock_waits_for_it() {
    let processes = owned(&[("doctest", 10), ("doctest", 11), ("lint", 20)]);
    let sightings = lock_sightings(&[contended(&[11], &[20])], &processes, |_| true);
    assert_eq!(pairs(&sightings), [("lint", "doctest")]);
    assert_eq!(
        sightings[0].resource,
        Resource::FileLock {
            device: "00:26".into(),
            inode: 259
        }
    );
}

#[test]
fn a_lock_held_outside_the_commands_or_within_one_names_no_wait() {
    let processes = owned(&[("lint", 20), ("lint", 21)]);
    // An editor holds one lock, and lint blocks on its own.
    let locks = [contended(&[99], &[20]), contended(&[21], &[20])];
    assert!(lock_sightings(&locks, &processes, |_| true).is_empty());
}

#[test]
fn a_pid_whose_process_ended_counts_for_no_command() {
    let processes = owned(&[("doctest", 10), ("lint", 20)]);
    let alive = |process: &identity::Identity| process.pid != 10;
    assert!(lock_sightings(&[contended(&[10], &[20])], &processes, alive).is_empty());
}

fn command(id: &str, run: Run) -> AdmittedCommand {
    AdmittedCommand {
        id: id.into(),
        space: Some("api".into()),
        label: format!("shoal run {id}"),
        run,
        processes: None,
    }
}

#[test]
fn a_probe_keeps_the_scan_going_once_its_holder_runs() {
    let running = [
        command("lint", Run::Running),
        command("doctest", Run::Running),
    ];
    assert!(!scans(&running, Some(&[]), false));
    assert!(scans(&running, Some(&[]), true));
    assert!(scans(&running, Some(&[contended(&[11], &[20])]), false));
    let beside = [
        command("lint", Run::Running),
        command("doctest", Run::Paused),
    ];
    assert!(scans(&beside, None, false));
    assert!(!scans(
        &running[..1],
        Some(&[contended(&[11], &[20])]),
        true
    ));
}

#[test]
fn a_look_without_the_lock_table_reads_no_file_locks() {
    let commands = [
        command("lint", Run::Running),
        command("doctest", Run::Paused),
    ];
    let (look, _) = look(&commands, &[], None, &Progress::default());
    let sources: Vec<Source> = (look.readings.iter())
        .map(|reading| reading.source)
        .collect();
    assert_eq!(sources, [Source::Stall]);
}

/// A process that takes an exclusive lock on the file
/// `SHOAL_LOCK_HELPER_FILE` names, says so on stderr and holds it until its
/// stdin closes.
#[test]
#[ignore = "runs as a helper process of the command wait tests"]
fn lock_helper() {
    let Some(path) = std::env::var_os("SHOAL_LOCK_HELPER_FILE") else {
        return;
    };
    let file = std::fs::File::open(path).unwrap();
    file.lock().unwrap();
    eprintln!("locked");
    std::io::stdin().read_line(&mut String::new()).unwrap();
}

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use shoal_core::test_support::stalls;
    use std::{path::Path, process::Stdio, time::Duration};
    use tokio::{
        io::{AsyncBufReadExt, BufReader},
        process::{Child, Command as Process},
    };

    fn helper(path: &Path) -> Child {
        Process::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "command_waits::tests::lock_helper",
                "--ignored",
                "--nocapture",
            ])
            .env("SHOAL_LOCK_HELPER_FILE", path)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap()
    }

    async fn locked(child: &mut Child) {
        let mut lines = BufReader::new(child.stderr.take().unwrap()).lines();
        let said = stalls::guard("the holder to take the lock", async {
            while let Some(line) = lines.next_line().await.unwrap() {
                if line == "locked" {
                    return true;
                }
            }
            false
        });
        assert!(said.await, "the holder ended before it took the lock");
    }

    fn captured(child: &Child) -> identity::Identity {
        identity::capture(child.id().unwrap()).unwrap().unwrap()
    }

    /// Two isolated processes, each a command's, contend for a lock as two
    /// builds of one workspace contend for Cargo's build directory.
    #[tokio::test]
    async fn the_lock_table_shows_which_command_blocks_on_which() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("lock");
        std::fs::write(&path, "").unwrap();
        let mut holder = helper(&path);
        locked(&mut holder).await;
        let waiter = helper(&path);
        let processes = vec![
            (Command::from("doctest"), captured(&holder)),
            (Command::from("lint"), captured(&waiter)),
        ];
        let alive = |process: &identity::Identity| identity::alive(process).unwrap();
        let sightings = stalls::guard("lint to block on doctest's lock", async {
            loop {
                let contended = locks::contended().unwrap().unwrap();
                let sightings = lock_sightings(&contended, &processes, alive);
                if !sightings.is_empty() {
                    return sightings;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await;
        assert_eq!(pairs(&sightings), [("lint", "doctest")]);
    }
}
