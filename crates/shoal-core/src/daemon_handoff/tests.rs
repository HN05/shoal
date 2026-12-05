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
