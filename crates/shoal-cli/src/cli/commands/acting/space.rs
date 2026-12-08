use crate::cli::{
    args::space::{RenameArgs, SpaceCommand},
    commands::spaces,
    ui::Acting,
};

pub(super) fn acting(command: &SpaceCommand) -> Option<Acting> {
    Some(match command {
        SpaceCommand::Open(_) => spaces::opening(),
        // As its dispatch reads it: a name renames the space, and without
        // one a rename asks for the name; only --request asks its agent.
        SpaceCommand::Rename(RenameArgs {
            name: Some(_),
            request: false,
            ..
        })
        | SpaceCommand::Rename(RenameArgs {
            space: None,
            request: false,
            ..
        }) => spaces::renaming(),
        SpaceCommand::Rename(_) => spaces::asking(),
        SpaceCommand::Read(args) => spaces::reading(spaces::Reading::Read, args.reads.clone()),
        SpaceCommand::Unread(args) => {
            spaces::reading(spaces::Reading::Unread, args.reading.reads.clone())
        }
        // It names both spaces, so it picks none.
        SpaceCommand::Inbox(_)
        | SpaceCommand::Reparent(_)
        | SpaceCommand::List(_)
        | SpaceCommand::Status(_)
        | SpaceCommand::Log(_) => return None,
    })
}
