use super::*;

#[test]
fn a_blocked_request_joins_the_lock_it_waits_for() {
    let table = "\
1: POSIX  ADVISORY  WRITE 1001 fd:01:524 0 EOF
120: FLOCK  ADVISORY  WRITE 3185290 00:26:259 0 EOF
120: -> FLOCK  ADVISORY  WRITE 3201409 00:26:259 0 EOF
120: -> FLOCK  ADVISORY  READ 3201500 00:26:259 0 EOF
";
    assert_eq!(
        parse(table),
        [Contended {
            device: "00:26".into(),
            inode: 259,
            holders: vec![3_185_290],
            waiters: vec![3_201_409, 3_201_500],
        }]
    );
}

#[test]
fn an_open_file_description_s_lock_names_no_holder() {
    let table = "\
7: OFDLCK ADVISORY  WRITE -1 08:02:77 0 EOF
7: -> OFDLCK ADVISORY  WRITE -1 08:02:77 0 EOF
8: FLOCK  ADVISORY  WRITE 40 08:02:78 0 EOF
8: -> FLOCK  ADVISORY  WRITE 41 08:02:78 0 EOF
";
    let locks = parse(table);
    let pids: Vec<_> = (locks.iter())
        .map(|lock| (lock.holders.clone(), lock.waiters.clone()))
        .collect();
    assert_eq!(pids, [(vec![40], vec![41])]);
}

#[test]
fn a_line_it_cannot_read_is_left_out() {
    assert!(parse("garbage\n5: FLOCK\n").is_empty());
}

/// A process that takes an exclusive lock on the file
/// `SHOAL_LOCK_HELPER_FILE` names, says so on stderr and holds it until its
/// stdin closes.
#[test]
#[ignore = "runs as a helper process of the lock table tests"]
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
    use crate::test_support::stalls;
    use std::{path::Path, process::Stdio, time::Duration};
    use tokio::{
        io::{AsyncBufReadExt, BufReader},
        process::{Child, Command},
    };

    fn helper(path: &Path) -> Child {
        Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "process::locks::tests::lock_helper",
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

    /// Wait until `child` says it holds the lock.
    async fn locked(child: &mut Child, who: &str) {
        let mut lines = BufReader::new(child.stderr.take().unwrap()).lines();
        let awaited = format!("{who} to take the lock");
        let said = stalls::guard(awaited, async {
            while let Some(line) = lines.next_line().await.unwrap() {
                if line == "locked" {
                    return true;
                }
            }
            false
        });
        assert!(said.await, "{who} ended before it took the lock");
    }

    fn blocked_on(pid: u32) -> Option<Contended> {
        let locks = contended().unwrap().unwrap();
        locks.into_iter().find(|lock| lock.waiters.contains(&pid))
    }

    #[tokio::test]
    async fn the_table_names_the_holder_of_the_lock_a_process_blocks_on() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("lock");
        std::fs::write(&path, "").unwrap();
        let mut holder = helper(&path);
        locked(&mut holder, "the holder").await;
        let mut waiter = helper(&path);
        let waiter_pid = waiter.id().unwrap();
        // The kernel lists the request once the waiter blocks, which no
        // signal announces.
        let lock = stalls::guard("the waiter to block on the lock", async {
            loop {
                if let Some(lock) = blocked_on(waiter_pid) {
                    return lock;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await;
        assert_eq!(lock.holders, [holder.id().unwrap()]);
        // Once the holder ends, the waiter takes the lock and waits no more.
        drop(holder.stdin.take());
        stalls::guard("the holder to end", holder.wait())
            .await
            .unwrap();
        locked(&mut waiter, "the waiter").await;
        assert_eq!(blocked_on(waiter_pid), None);
    }
}
