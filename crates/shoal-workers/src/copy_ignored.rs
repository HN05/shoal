use std::path::{Path, PathBuf};

use anyhow::{Result, ensure};

use crate::git;

/// The worker then becomes the setup command, so its exit status and signals
/// are the execution's.
pub async fn copy_ignored_worker(
    exclude: &[String],
    setup_cmd: Option<PathBuf>,
    scoped: bool,
) -> Result<i32> {
    ensure!(scoped, "copy-ignored worker requires a tracked execution");
    // Tracked setup runs in the workspace root.
    let workspace = std::env::current_dir()?;
    let copied = git::ignored::copy(&workspace, exclude).await?;
    if copied > 0 {
        eprintln!(
            "Copied {copied} ignored file{} from the repository checkout",
            if copied == 1 { "" } else { "s" }
        );
    }
    match setup_cmd {
        Some(setup_cmd) => Err(become_setup(&setup_cmd)),
        None => Ok(0),
    }
}

fn become_setup(setup_cmd: &Path) -> anyhow::Error {
    let mut setup = std::process::Command::new(setup_cmd);
    crate::env::hand_down(&mut setup);
    let error = std::os::unix::process::CommandExt::exec(&mut setup);
    anyhow::Error::new(error).context(format!("run {}", setup_cmd.display()))
}
