use super::*;
#[cfg(target_os = "linux")]
use shoal_core::process::{control_group, work_slice};

#[tokio::test]
async fn without_a_launcher_the_step_stays_in_the_parent_group() {
    let mut command = Command::new("/bin/sh");
    command.args(["-c", "exit 17"]);
    assert!(Scope::prepare(&mut command, &[]).await.unwrap().is_none());
    assert_eq!(command.status().await.unwrap().code(), Some(17));
}

#[cfg(target_os = "linux")]
#[tokio::test]
#[ignore = "requires a live systemd user manager and the installed work slice"]
async fn seed_and_child_charge_the_task_slice_until_scope_drop() {
    verify_scope(false).await;
    verify_scope(true).await;
}

#[cfg(target_os = "linux")]
async fn verify_scope(crash: bool) {
    use shoal_core::test_support::stalls::guard;

    let launcher = [
        "systemd-run",
        "--user",
        "--scope",
        "--quiet",
        "--expand-environment=no",
        "--collect",
        "--slice=shoal-work-task.slice",
        "--",
    ]
    .map(OsString::from);
    let jobs = shoal_core::jobserver::Jobserver::create().unwrap();
    let mut command = Command::new("/bin/sh");
    jobs.pass_to(command.as_std_mut());
    command
        .envs(jobs.environment(command.as_std(), |_| None))
        .args([
            "-c",
            r#"
            fd=${MAKEFLAGS##*--jobserver-fds=}
            test -p "/proc/self/fd/${fd%%,*}" || exit 1
            setsid sh -c 'echo $$; exec sleep 120' &
            wait
        "#,
        ])
        .stdout(Stdio::piped())
        .kill_on_drop(true);
    let mut scope = Scope::prepare(&mut command, &launcher)
        .await
        .unwrap()
        .unwrap();
    let mut step = command.spawn().unwrap();
    let pid = step.id().unwrap();
    use tokio::io::{AsyncBufReadExt, BufReader};
    let mut lines = BufReader::new(step.stdout.take().unwrap()).lines();
    let child = lines.next_line().await.unwrap().unwrap().parse().unwrap();
    for process in [pid, child] {
        assert_eq!(oom::group_of(process).unwrap().as_ref(), Some(&scope.path));
        assert!(work_slice::holds(process), "{process}");
    }
    let path = scope.path.clone();
    assert_eq!(
        path.parent().unwrap().file_name().unwrap(),
        "shoal-work-task.slice"
    );
    let held = control_group::working_set(&path).unwrap().unwrap();
    let work = control_group::working_set(path.ancestors().nth(2).unwrap())
        .unwrap()
        .unwrap();
    assert!(held > 0 && work >= held, "{held} of {work}");
    if crash {
        let pipe = scope.keeper.stdin.take().unwrap().into_owned_fd().unwrap();
        let mut daemon = Command::new("sleep")
            .arg("120")
            .stdout(Stdio::from(pipe))
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        daemon.kill().await.unwrap();
    } else {
        scope.stop().await.unwrap();
        assert!(!populated(&path).unwrap(), "{}", path.display());
    }
    guard("the step's end and the path's removal", async {
        step.wait().await.unwrap();
        while path.exists() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await;
}
