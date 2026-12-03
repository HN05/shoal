//! How every process the `shoal` binary runs supervises its daemon
//! connections.
use crate::{
    client::connection::{CommandPaths, Reaching, Supervision},
    daemon_owner,
};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{paths::Paths, processes::Identity};

pub struct Command;

impl Supervision for Command {
    fn owner(&self, paths: &Paths) -> Option<Identity> {
        daemon_owner::owner(paths)
    }

    fn waiting_for_update(&self) {
        eprintln!("Waiting for the daemon to restart with the installed update...");
    }

    fn waiting_for_restart(&self) {
        eprintln!("The daemon is exiting; waiting for it to start again...");
    }

    /// The command asks to reach the spaces as its own command line, which
    /// the approval requests show, and runs under the grant from then on.
    fn reach<'a>(&'a self, paths: &'a Paths, spaces: &'a [SpaceId]) -> Reaching<'a> {
        Box::pin(async move {
            let paths = CommandPaths::from(paths.clone());
            let command = crate::cli::commands::authorization::command_line();
            let granted =
                crate::client::approvals::authorize_reach(&paths, command, spaces.to_vec());
            if let Some(token) = granted.await? {
                shoal_protocol::env::act_under_grant(token);
            }
            Ok(())
        })
    }
}
