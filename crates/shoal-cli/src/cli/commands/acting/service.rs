use crate::cli::{
    args::{
        hub::HubCommand,
        service::{ConfigCommand as Config, DaemonCommand, ServiceCommand as Service},
    },
    commands::configuration,
    ui::Acting,
};

/// Only showing a workspace's configuration picks a workspace.
pub(super) fn acting(command: &Service) -> Option<Acting> {
    match command {
        Service::Config {
            command: Config::Show(_),
        } => Some(configuration::reading()),
        Service::Config {
            command:
                Config::Set(_)
                | Config::Unset(_)
                | Config::Reference(_)
                | Config::Install(_)
                | Config::Reset(_)
                | Config::Reload(_)
                | Config::Setup(_),
        } => None,
        Service::Update(_)
        | Service::Daemon {
            command:
                DaemonCommand::Install(_)
                | DaemonCommand::Start(_)
                | DaemonCommand::Stop(_)
                | DaemonCommand::Restart(_)
                | DaemonCommand::Run(_)
                | DaemonCommand::Slow(_)
                | DaemonCommand::Dump(_)
                | DaemonCommand::Connect(_),
        }
        | Service::Hub {
            command:
                HubCommand::Pair(_)
                | HubCommand::Join(_)
                | HubCommand::Leave(_)
                | HubCommand::Ls(_)
                | HubCommand::Update(_)
                | HubCommand::Revoke(_)
                | HubCommand::Rename(_),
        } => None,
    }
}
