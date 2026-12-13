use super::super::{Snapshot, displaced::Staging, ensure_no_symlink, with_directories};
use anyhow::Result;
use std::{collections::HashSet, fs, path::Path, time::SystemTime};

impl Snapshot {
    pub(in crate::seed) fn install_reset(
        &self,
        staging: &Staging,
        root: &Path,
        changed: &HashSet<String>,
    ) -> Result<()> {
        self.touch_changes(root, changed)?;
        staging.swap(root, &self.paths)?;
        self.restore_times(root, changed)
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
