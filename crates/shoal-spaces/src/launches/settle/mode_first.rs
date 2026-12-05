//! The mode a caller picks before its start's repository, where that mode
//! decides whether the start needs one. `docs/design/spaces.md` (Settling a
//! start) describes the order.
use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::Result;
use shoal_protocol::launches::{Launch, settling::Starts};

use super::mode::{self, ModeChoice};
use super::step::{Asks, Step};
use crate::scope::Caller;
use shoal_core::launches::{fit, labels};

impl Spaces {
    /// Puts the mode the caller picks in the launch as a named one, which
    /// the machine the start goes to refuses where it does not define it,
    /// where [`picks_first`] says so. The modes offered are those that
    /// decide whether the start needs a repository.
    pub(super) async fn mode_before_repository(
        &self,
        daemon: &dyn Daemon,
        launch: &mut Launch,
        (found, asks, starts): (bool, Asks, Starts),
        caller: &Caller,
    ) -> Result<Step<()>> {
        if !picks_first(launch, found, asks, starts)? {
            return Ok(Step::Settled(()));
        }
        let modes = self.repository_modes(daemon, launch, caller).await?;
        Ok(
            match mode::chosen(launch, ModeChoice::Pick(None), &modes)? {
                Step::Settled(picked) => {
                    launch.mode = Some(picked);
                    Step::Settled(())
                }
                Step::Open(open) => Step::Open(open),
            },
        )
    }
}

/// Whether the caller picks the mode of a start's agent before its
/// repository: it picks, the start `found` no repository, and only its mode
/// decides whether it needs one, since it names none, takes none from a
/// setup or an item's labels, and its arguments call for no repository.
pub(super) fn picks_first(
    launch: &Launch,
    found: bool,
    asks: Asks,
    starts: Starts,
) -> Result<bool> {
    Ok(asks.picks
        && starts == Starts::Agent
        && !found
        && launch.mode.is_none()
        && launch.setup.is_none()
        && !fit::requires_repository(launch)?
        && !labels::names_item(launch)?)
}

#[cfg(test)]
mod tests;
