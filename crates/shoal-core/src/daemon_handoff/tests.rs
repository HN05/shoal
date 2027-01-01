use super::*;

#[test]
fn an_inherited_child_is_reaped_once_it_exits() -> Result<()> {
    // Dropping a std child leaves it unreaped, as the image an exec replaced
    // left its children.
    let pid = Command::new("true").spawn()?.id();
    reap(pid);
    let pid = crate::process::pid(pid).context("the child's ID names a process")?;
    let waited = waitpid(Some(pid), WaitOptions::NOHANG);
    assert!(
        matches!(waited, Err(Errno::CHILD)),
        "the child was not reaped: {waited:?}"
    );
    Ok(())
}

#[test]
fn the_next_daemon_gets_the_handoff_but_not_what_this_one_started_from() {
    let command = command(Path::new("/installed/shoal"), Path::new("/state"), [7, 8]);
    let given = |name: &str| {
        (command.get_envs())
            .find(|(variable, _)| *variable == name)
            .map(|(_, value)| value.and_then(std::ffi::OsStr::to_str))
    };
    assert_eq!(given(DAEMON_HANDOFF), Some(Some("7,8")));
    let own = [
        crate::env::RELEASE_INVOKED,
        crate::env::RELEASE_INVOKED_IDENTITY,
        crate::env::RELEASE_LOCKS,
        #[cfg(target_os = "macos")]
        crate::env::RESPONSIBILITY_CLAIMED,
    ];
    for name in own {
        assert_eq!(given(name), Some(None), "{name}");
    }
}
