use super::super::{Snapshot, ensure_no_symlink, with_directories};
use anyhow::Result;
use shoal_core::fsutil::off_runtime;
use shoal_protocol::cleanup::OutputOutcome;
use std::sync::Arc;
use std::{collections::HashSet, fs, path::Path, time::SystemTime};

impl Snapshot {
    pub(in crate::seed) async fn install_reset(
        self: &Arc<Self>,
        root: &Path,
        changed: HashSet<String>,
        swap: impl AsyncFnOnce() -> Result<OutputOutcome>,
    ) -> Result<OutputOutcome> {
        let snapshot = self.clone();
        let root = root.to_owned();
        let (snapshot, root, changed) = off_runtime::run(move || {
            snapshot.touch_changes(&root, &changed)?;
            Ok((snapshot, root, changed))
        })
        .await?;
        let outcome = swap().await?;
        if matches!(outcome, OutputOutcome::Reset { .. }) {
            off_runtime::run(move || snapshot.restore_times(&root, &changed)).await?;
        }
        Ok(outcome)
    }

    fn touch_changes(&self, root: &Path, changed: &HashSet<String>) -> Result<()> {
        let now = SystemTime::now();
        for path in with_directories(changed.iter().map(String::as_str)) {
            if self
                .settings
                .paths
                .iter()
                .any(|out| Path::new(path).starts_with(out))
                || ensure_no_symlink(root, path).is_err()
            {
                continue;
            }
            let full = root.join(path);
            match full.symlink_metadata() {
                Ok(meta) if meta.is_file() || meta.is_dir() => {
                    fs::File::open(full)?.set_modified(now)?
                }
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                    return Err(error.into());
                }
                _ => {}
            }
        }
        Ok(())
    }
}
