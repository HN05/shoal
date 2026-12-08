//! Commands that act on any space, a workspace or a chat.
mod done;
mod list;
mod open;
mod reads;
mod remove;
mod rename;
mod reparent;
mod status;
mod watch;

pub(super) use done::{done, marking, undoing, undone};
pub(super) use list::list;
pub(super) use open::{open, opening};
pub(in crate::cli::commands) use reads::acting as reading;
pub(super) use reads::{Reading, read};
pub(super) use remove::{remove, removing};
pub(super) use rename::{Asked, asked, asking, rename, rename_picked, renaming, request_name};
pub(super) use reparent::reparent;
pub(super) use status::status;
pub(super) use watch::watch_items;
