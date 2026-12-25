use crate::cli::{args::space::SpaceCommand, commands::spaces, ui::Acting};

pub(super) fn acting(command: &SpaceCommand) -> Option<Acting> {
    Some(match command {
        SpaceCommand::Open(_) => spaces::opening(),
        SpaceCommand::Set(args) => spaces::setting(args),
        // It names both spaces, so it picks none.
        SpaceCommand::Inbox(_)
        | SpaceCommand::Reparent(_)
        | SpaceCommand::List(_)
        | SpaceCommand::Status(_)
        | SpaceCommand::Log(_) => return None,
    })
}
