use crate::cli::{
    args::create::CreateCommand,
    commands::{convert, start},
    ui::Acting,
};

pub(super) fn acting(command: &CreateCommand) -> Option<Acting> {
    Some(match command {
        CreateCommand::Start(_) => start::starting(),
        CreateCommand::Convert(args) => {
            let (mode, _) = args.named().ok()?;
            convert::converting(mode, args.change())
        }
        // A contribution forks a repository, not a space.
        CreateCommand::Contribute(_) => return None,
    })
}
