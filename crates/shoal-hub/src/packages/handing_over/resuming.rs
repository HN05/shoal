//! Bringing back what a space saved once it stays on this machine after a
//! hand-over cancelled its restores, and telling the user of the stopped
//! commands it saved, which no resume reruns.
use shoal_daemon_base::alerts::About;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::alerts::AlertKind;
use shoal_selectors::Selector;

use crate::{Hub, daemon::Daemon, log};

impl Hub {
    /// Bring back what the space `id` saved, which this machine left and
    /// keeps after all, as the hub refused its release. The user hears of
    /// the stopped commands it saved.
    pub(super) async fn resume_left(&self, daemon: &dyn Daemon, id: &SpaceId) {
        match daemon.agents().resume_space(id).await {
            Ok(commands) if commands.is_empty() => {}
            Ok(commands) => {
                let (about, shown, _) = shown_space(daemon, id).await;
                let message = format!("{shown} stays here{}", stopped_commands(&commands));
                (self.notify(daemon, about, AlertKind::HandoverFailed, message)).await;
            }
            Err(error) => log!("hub: space {id} stays here, but did not resume: {error:#}"),
        }
    }

    /// Bring back what the space `id` saved, which this machine released
    /// while the hub chose no other machine for it, and tell the user.
    pub(super) async fn resume_unchosen(&self, daemon: &dyn Daemon, id: &SpaceId) {
        let (about, shown, selector) = shown_space(daemon, id).await;
        let left = "which this machine handed over while the hub's answer never came, went to no other machine";
        let message = match daemon.agents().resume_space(id).await {
            Ok(commands) => format!(
                "{shown}, {left}, so it continues here{}",
                stopped_commands(&commands)
            ),
            Err(error) => format!(
                "{shown}, {left}, but did not resume here: {error:#}; shoal resume {selector} continues it"
            ),
        };
        (self.notify(daemon, about, AlertKind::HandoverFailed, message)).await;
    }
}

/// What the user's alerts about the space `id` are about, how they name
/// it, and how a command selects it.
async fn shown_space(daemon: &dyn Daemon, id: &SpaceId) -> (About, String, String) {
    match daemon.spaces().find_space(id).await {
        Ok(Some(space)) => (
            About::space(&space.name, &space.id),
            format!("{} ({})", space.name, Selector::from(space.number)),
            Selector::from(space.number).to_string(),
        ),
        _ => (About::named(None), id.to_string(), id.to_string()),
    }
}

/// The stopped `commands` a resume reports rather than reruns, as a clause
/// of an alert; nothing without them.
fn stopped_commands(commands: &[Vec<String>]) -> String {
    if commands.is_empty() {
        return String::new();
    }
    let shown: Vec<String> = (commands.iter())
        .map(|command| format!("`{}`", command.join(" ")))
        .collect();
    format!(
        "; shoal does not rerun the commands it stopped, which were {}",
        shown.join(", ")
    )
}

#[cfg(test)]
mod tests;
