//! The copies of the files a test keeps here.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_protocol::files::SentFile;

use super::Recorded;
use crate::daemon::Files;

impl Files for Recorded {
    fn kept_copies(&self, files: Vec<SentFile>) -> BoxFuture<'_, Result<Vec<SentFile>>> {
        let kept = (files.iter())
            .filter_map(|file| {
                (self.kept.iter()).find(|kept| (kept.id, &kept.space) == (file.id, &file.space))
            })
            .cloned()
            .collect();
        Box::pin(async { Ok(kept) })
    }
}
