//! The files each branch head changed since its fork point, kept until the
//! head moves.
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use anyhow::Result;
use shoal_refs::CommitId;

use crate::git;

/// The files each checked head changed, by head.
#[derive(Default)]
pub struct ChangedFiles(Mutex<HashMap<CommitId, Arc<Vec<String>>>>);

impl ChangedFiles {
    /// The files `head` changed since its fork point from `default`, in the
    /// repository at `path`. A head's branch forked where it forked, so the
    /// list holds while the head does.
    pub(super) async fn of(
        &self,
        path: &Path,
        head: &CommitId,
        default: &CommitId,
    ) -> Result<Arc<Vec<String>>> {
        if let Some(files) = self.lock().get(head) {
            return Ok(files.clone());
        }
        let files =
            git::conflicts::changed_since_fork(path, head.as_str(), default.as_str()).await?;
        let files = Arc::new(files);
        self.lock().insert(head.clone(), files.clone());
        Ok(files)
    }

    /// Forget the heads not in `heads`, which moved on or went.
    pub(super) fn keep_only(&self, heads: &HashSet<CommitId>) {
        self.lock().retain(|head, _| heads.contains(head));
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<CommitId, Arc<Vec<String>>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
