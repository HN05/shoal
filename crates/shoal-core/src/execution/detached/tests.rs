use std::time::Duration;

use tokio::process::Command;

use super::*;

/// Whether a process with ID `pid` exists, a zombie included.
fn exists(pid: rustix::process::Pid) -> bool {
    rustix::process::test_kill_process(pid).is_ok()
}

#[tokio::test]
async fn a_detached_execution_s_wrapper_is_reaped_once_it_exits() -> Result<()> {
    let wrapper = Command::new("true").spawn()?;
    let pid = crate::process::pid(wrapper.id().context("the wrapper has an ID")?)
        .context("the wrapper's ID names a process")?;
    let execution = DetachedExecution {
        launch: DetachedLaunch {
            execution_id: ExecutionId::from("execution".to_owned()),
            pid: 0,
            log: PathBuf::new(),
        },
        wrapper,
    };
    execution.detach();
    // An unreaped wrapper stays a zombie, which signal 0 still finds; this
    // only hangs, until the guard, while it is never reaped.
    timeout(Duration::from_secs(60), async {
        while exists(pid) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .context("the wrapper was never reaped")?;
    Ok(())
}

/// A daemon that keeps the wrapper waiting past any fixed limit keeps the
/// launch waiting too: leaving would break the wrapper's report.
#[tokio::test(start_paused = true)]
async fn a_launch_waits_for_its_wrapper_s_report_however_long_it_takes() -> Result<()> {
    let log = tempfile::NamedTempFile::new()?;
    let report = r#"{"execution_id":"execution","pid":7,"log":"/log"}"#;
    let child = Command::new("sh")
        .args(["-c", &format!("sleep 0.2; echo '{report}'")])
        .stdout(Stdio::piped())
        .spawn()?;
    let launch = DetachedCommand {
        log: log.path().to_owned(),
        child,
    };
    // The paused clock jumps to any timer while the report is pending.
    let started = launch.start().await?.detach();
    assert_eq!(started.pid, 7);
    Ok(())
}
