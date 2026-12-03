use crate::cli::{
    args::space::{RenameArgs, SpaceCommand},
    commands::spaces,
    ui::Acting,
};

pub(super) fn acting(command: &SpaceCommand) -> Option<Acting> {
    Some(match command {
        SpaceCommand::Open(_) => spaces::opening(),
        // As its dispatch reads it: a name renames the space, and without
        // one only a bare rename picks one to rename; otherwise its agent
        // is asked to name it.
        SpaceCommand::Rename(RenameArgs {
            name: Some(_),
            request: false,
            ..
        }) => spaces::renaming(),
        SpaceCommand::Rename(RenameArgs {
            space: None,
            name: None,
            request: false,
            by_item,
        }) if by_item.is_empty() => spaces::renaming(),
        SpaceCommand::Rename(_) => spaces::asking(),
        SpaceCommand::Inbox(_)
        | SpaceCommand::List(_)
        | SpaceCommand::Status(_)
        | SpaceCommand::Log(_) => return None,
    })
}
