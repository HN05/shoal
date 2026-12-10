use crate::cli::{
    args::{
        network::NetworkCommand,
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
                | Config::Check(_)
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
        | Service::Network {
            command:
                NetworkCommand::Pair(_)
                | NetworkCommand::Join(_)
                | NetworkCommand::Leave(_)
                | NetworkCommand::Ls(_)
                | NetworkCommand::Revoke(_)
                | NetworkCommand::Rename(_),
        } => None,
    }
}
