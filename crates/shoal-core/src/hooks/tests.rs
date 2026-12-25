use std::path::Path;

use shoal_protocol::model::SpaceRef;

use super::*;

fn below(parent: &str) -> crate::model::Space {
    let mut space = shoal_protocol::test_support::chat("job", None, "chat", Path::new("/job"));
    space.parent = Some(SpaceRef {
        id: SpaceId::from(parent),
        name: "parent".into(),
        worktree: None,
    });
    space
}

#[test]
fn the_machine_s_own_work_runs_no_hooks() {
    assert!(!runs_hooks(&below(SpaceId::SYSTEM)));
    assert!(runs_hooks(&below("chat")));
}

#[tokio::test]
async fn cancellation_before_launch_skips_post_setup() -> Result<()> {
    let root = tempfile::tempdir()?;
    let workspace = shoal_protocol::test_support::workspace("job", "repo", "main", root.path());
    let error = run_until(
        Hook::PostSetup,
        &workspace,
        &root.path().join("missing"),
        (&Paths::for_test(root.path()), &Environment::default()),
        &BTreeMap::new(),
        std::future::ready(()),
    )
    .await
    .unwrap_err();
    assert!(error.to_string().contains("stopped"), "{error:#}");
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn a_detached_hook_that_never_finishes_times_out() -> Result<()> {
    let root = tempfile::tempdir()?;
    let workspace = shoal_protocol::test_support::workspace("job", "repo", "main", root.path());
    let script = root.path().join("hook");
    crate::test_support::install_hook_script(&script, "kill -STOP $$");
    let error = run_detached(
        Hook::PreRemove,
        &workspace,
        &script,
        (&Paths::for_test(root.path()), &Environment::default()),
        &BTreeMap::new(),
    )
    .await
    .unwrap_err();
    assert!(error.to_string().contains("60 seconds"), "{error:#}");
    Ok(())
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn without_a_scope_the_hook_runs_at_work_priority_in_the_parent_cgroup() -> Result<()> {
    let mut hook = Command::new("/bin/sh");
    hook.args(["-c", "ps -o ni= -p $$; cat /proc/$$/cgroup"]);
    let command = work_command(hook, &SpaceId::from("job"), &[]);
    let output = crate::subprocess::Run::new(command).output().await?;
    let (nice, group) = output.split_once('\n').context("missing cgroup")?;
    let own = rustix::process::getpriority_process(None)?;
    assert_eq!(nice.trim().parse::<i32>()?, own.max(10));
    assert_eq!(group, std::fs::read_to_string("/proc/self/cgroup")?);
    Ok(())
}

#[cfg(target_os = "linux")]
#[tokio::test]
#[ignore = "requires a live systemd user manager and SHOAL_DEV_USER_FILES=1"]
async fn repository_hook_scope_keeps_a_background_child_after_success() -> Result<()> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    use crate::test_support::stalls::guard;

    let root = tempfile::tempdir_in("/tmp")?;
    let workspace =
        shoal_protocol::test_support::workspace("hook-test", "repo", "main", root.path());
    let script = root.path().join("hook");
    let listener = tokio::net::UnixListener::bind(root.path().join("child"))?;
    crate::test_support::install_hook_script(
        &script,
        r#"
set -eu
test "$SHOAL_SPACE" = hook-test
test "$SHOAL_HOOK" = pre_setup
test "$XDG_RUNTIME_DIR" = /private
test -z "${SHOAL_EXECUTION_ID+x}${SHOAL_SCOPE_TOKEN+x}"
test "$(ps -o pgid= -p $$)" -eq "$$"
cat /proc/$$/cgroup > hook.group
python3 -c '
import socket
with socket.socket(socket.AF_UNIX) as connection:
    connection.settimeout(60)
    connection.connect("child")
    if connection.recv(1):
        connection.sendall(open("/proc/self/cgroup", "rb").read())
' >/dev/null 2>&1 &
"#,
    );
    run_detached(
        Hook::PreSetup,
        &workspace,
        &script,
        (&Paths::for_test(root.path()), &Environment::inherited()),
        &BTreeMap::from([("XDG_RUNTIME_DIR".to_owned(), "/private".into())]),
    )
    .await?;
    let hook = std::fs::read_to_string(root.path().join("hook.group"))?;
    assert!(hook.contains("/shoal-work-task.slice/"), "{hook}");
    assert_eq!(
        crate::process::work_slice::scope_space(&hook),
        Some("hook-test")
    );
    let mut child = String::new();
    guard("the background child's answer", async {
        let (mut connection, _) = listener.accept().await?;
        connection.write_all(b"?").await?;
        connection.read_to_string(&mut child).await
    })
    .await?;
    assert_eq!(child, hook);
    Ok(())
}
