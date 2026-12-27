use crate::cli::args::items::LinkArgs;
use crate::cli::args::items::ReadyArgs;
use crate::cli::args::items::UnlinkArgs;
use crate::cli::args::items::WatchArgs;
use crate::cli::{
    args::items::ItemsCommand,
    commands::{links, threads},
    ui::Acting,
};

pub(super) fn acting(command: &ItemsCommand) -> Option<Acting> {
    match command {
        // A thread is linked by its number, and a review watched by its ID.
        ItemsCommand::Link(LinkArgs { items, .. }) | ItemsCommand::Unlink(UnlinkArgs { items })
            if threads::selects_thread(items) =>
        {
            None
        }
        ItemsCommand::Watch(WatchArgs { items, .. }) if items.review().is_some() => None,
        // Outside a space, they are the user's.
        ItemsCommand::Watch(WatchArgs { save: true, .. }) | ItemsCommand::Unwatch(_) => None,
        ItemsCommand::Link(LinkArgs { items, .. }) => Some(links::linking(items.relation().ok()?)),
        ItemsCommand::Unlink(UnlinkArgs { items }) => {
            Some(links::unlinking(items.relation().ok()?))
        }
        ItemsCommand::Watch(_) => Some(links::watching()),
        ItemsCommand::Ready(ReadyArgs { undo: true, .. }) => Some(links::clearing()),
        ItemsCommand::Ready(_) => Some(links::marking()),
        // Items are viewed in the context of the space they name.
        ItemsCommand::View(_) => None,
    }
}
