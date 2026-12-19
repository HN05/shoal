use crate::cli::{
    args::sessions::{
        QueueArgs, QueueCommand, RestartArgs, RestoreArgs, SessionsCommand, TriggerCommand,
    },
    commands::{demo, restart, restore, sessions},
    ui::Acting,
};

pub(super) fn acting(command: &SessionsCommand) -> Option<Acting> {
    Some(match command {
        SessionsCommand::Attach(_) => sessions::attaching(),
        SessionsCommand::Demo {
            command: Some(command),
            ..
        } => return demo::acting(command),
        SessionsCommand::Demo { command: None, .. } => return None,
        SessionsCommand::Restore(RestoreArgs {
            checkpoint: Some(_),
            ..
        }) => restore::returning(),
        SessionsCommand::Restart(RestartArgs { cancel: true, .. }) => restart::cancelling(),
        SessionsCommand::Restart(_) => restart::restarting(),
        // A resume and a reopening offer what was saved or removed, which
        // completion lists apart.
        SessionsCommand::Resume(_) | SessionsCommand::Restore(_) => return None,
        SessionsCommand::Queue(QueueArgs {
            command: None | Some(QueueCommand::Start(_) | QueueCommand::Cancel(_)),
            ..
        })
        | SessionsCommand::Trigger {
            command:
                TriggerCommand::Ls(_)
                | TriggerCommand::Pause(_)
                | TriggerCommand::Resume(_)
                | TriggerCommand::Run(_),
        }
        // A pause and a caffeine act on a machine, not a space.
        | SessionsCommand::Pause(_)
        | SessionsCommand::Unpause(_)
        | SessionsCommand::Caffeinate(_) => return None,
    })
}
