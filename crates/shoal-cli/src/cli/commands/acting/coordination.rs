use crate::cli::{
    args::{
        coordination::{
            AlertCommand, ChangeCommand, ChangesArgs, CoordinationCommand, DoneArgs, FilesAddArgs,
            FilesArgs, FilesCommand, PriorityArgs, ProgressArgs, SendArgs,
        },
        threads::{ThreadCommand, ThreadOpenArgs},
    },
    commands::{files, priority, progress, send, sleep, spaces, threads},
    ui::Acting,
};

pub(super) fn acting(command: &CoordinationCommand) -> Option<Acting> {
    Some(match command {
        CoordinationCommand::Send(SendArgs { in_chat: true, .. }) => send::marking(),
        CoordinationCommand::Send(_) => send::alerting(),
        CoordinationCommand::Thread { command } => return thread(command),
        CoordinationCommand::Files(FilesArgs {
            command: Some(FilesCommand::Add(FilesAddArgs { from: Some(_), .. })),
            ..
        }) => files::adding_from(),
        CoordinationCommand::Files(FilesArgs {
            command: Some(FilesCommand::Add(_)),
            ..
        }) => files::adding(),
        CoordinationCommand::Files(FilesArgs {
            command: Some(FilesCommand::Cp(_)),
            ..
        }) => files::showing(),
        CoordinationCommand::Files(FilesArgs {
            command: Some(FilesCommand::Rm(_)),
            ..
        }) => files::removing(),
        CoordinationCommand::Files(FilesArgs { command: None, .. }) => files::showing(),
        CoordinationCommand::Progress(ProgressArgs {
            status,
            steps,
            add_blocker,
            remove_blocker,
            ..
        }) => {
            let blocks = add_blocker.is_some() || remove_blocker.is_some();
            progress::reporting(status.is_some() || *steps || blocks)
        }
        CoordinationCommand::Sleep(_) => sleep::sleeping(),
        CoordinationCommand::Priority(PriorityArgs { priority, .. }) => {
            priority::setting(*priority)
        }
        CoordinationCommand::Done(DoneArgs { undo: true, .. }) => spaces::undoing(),
        CoordinationCommand::Done(_) => spaces::marking(),
        // Changes and alerts are the caller's own or picked by number.
        CoordinationCommand::Changes(ChangesArgs {
            command: None | Some(ChangeCommand::Claim(_) | ChangeCommand::Unclaim(_)),
            ..
        })
        | CoordinationCommand::Alert {
            command: AlertCommand::List(_) | AlertCommand::Withdraw(_) | AlertCommand::Clear(_),
        } => return None,
    })
}

/// Only opening a thread picks the space it goes to.
fn thread(command: &ThreadCommand) -> Option<Acting> {
    match command {
        ThreadCommand::Open(ThreadOpenArgs { kind, .. }) => Some(threads::opening(*kind)),
        ThreadCommand::Forward(_)
        | ThreadCommand::Resolve(_)
        | ThreadCommand::Switch(_)
        | ThreadCommand::Add(_)
        | ThreadCommand::Remove(_)
        | ThreadCommand::List(_) => None,
    }
}
