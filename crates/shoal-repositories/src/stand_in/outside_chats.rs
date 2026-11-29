//! No chat without a repository.
use std::path::{Path, PathBuf};

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::root_moves::{OutsideChat, Running};

use crate::daemon::OutsideChats;

/// No chat runs without a repository, so a move of `root_dir` carries no
/// chat's files.
pub(super) struct NoChats;

impl OutsideChats for NoChats {
    fn outside_dirs(&self, _: &Path) -> Vec<PathBuf> {
        Vec::new()
    }

    fn outside_chats_moving<'a>(
        &'a self,
        _: &'a Path,
        _: &'a Path,
        _: Running,
    ) -> BoxFuture<'a, Result<Vec<OutsideChat>>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn move_outside_chats<'a>(
        &'a self,
        _: Vec<OutsideChat>,
        _: &'a Path,
        _: &'a Path,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }
}
