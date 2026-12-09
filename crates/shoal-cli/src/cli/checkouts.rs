//! The Git state of this machine's checkouts that the CLI reads to pick among
//! the repositories the daemon lists: their origins and the checkout that
//! holds a directory.
pub(crate) use shoal_core::git::{containing_worktree, origin_url, origins};
