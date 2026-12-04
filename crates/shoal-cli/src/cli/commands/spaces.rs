//! Commands that act on any space, a workspace or a chat.
mod done;
mod list;
mod open;
mod remove;
mod rename;
mod status;
mod watch;

pub(super) use done::{done, marking, undoing, undone};
pub(super) use list::list;
pub(super) use open::{open, opening};
pub(super) use remove::{remove, removing};
pub(super) use rename::{Asked, asked, asking, rename, rename_picked, renaming, request_name};
pub(super) use status::status;
pub(super) use watch::watch_items;
