use super::*;
use anyhow::Context;
use std::process::{Command, Stdio};

#[test]
fn a_reaped_process_leaves_no_observation_through_its_open_directory() -> Result<()> {
    let mut child = Command::new("cat")
        .env_clear()
        .stdin(Stdio::piped())
        .spawn()?;
    let directory = Process::open(child.id());
    drop(child.stdin.take());
    child.wait()?;

    let process = directory?.context("open the live child's directory")?;
    let user = rustix::process::geteuid().as_raw();
    assert!(process.observe(user, Instant::now())?.is_none());
    Ok(())
}

#[test]
fn observations_take_identity_and_marks_from_the_same_directory() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let pid = std::process::id();
    let user = rustix::process::geteuid().as_raw();
    std::fs::write(dir.path().join("status"), format!("Uid: {user} {user}"))?;
    let stat = format!("{pid} (worker) S 17 {}42", "0 ".repeat(17));
    std::fs::write(dir.path().join("stat"), stat)?;
    let process = Process {
        pid,
        directory: File::open(dir.path())?.into(),
    };
    let observe = |environment: &[u8]| -> Result<_> {
        std::fs::write(dir.path().join("environ"), environment)?;
        process.observe(user, Instant::now())
    };

    let marked = observe(b"LANG=C\0SHOAL_SPACE=workspace\0OTHER=\xff\0")?.context("marked")?;
    assert_eq!(marked.lineage.parent_pid, 17);
    assert_eq!(
        marked.lineage.identity.birth,
        format!("{}:42", super::super::current_boot().unwrap())
    );
    let Evidence::Marked(marks) = marked.evidence else {
        anyhow::bail!("missing space marker");
    };
    assert_eq!(marks.space.as_deref(), Some("workspace"));

    let unmarked = observe(b"LANG=C\0")?.context("unmarked")?;
    assert!(matches!(unmarked.evidence, Evidence::Unmarked));
    // An empty read needs a live identity check. The PID names the test process.
    assert!(observe(b"\0")?.is_none());
    Ok(())
}
