use super::super::Snapshot;
use anyhow::Result;
use shoal_core::fsutil::off_runtime;
use shoal_protocol::cleanup::OutputOutcome;
use std::sync::Arc;
use std::{collections::HashSet, path::Path};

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
}
