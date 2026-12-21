//! `docs/design/spaces.md` (Settling a start) describes the order.
use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::Result;
use shoal_protocol::launches::{Launch, settling::Starts};

use super::mode::{self, ModeChoice};
use super::step::{Asks, Step};
use crate::scope::Caller;
use shoal_core::launches::{fit, labels};

impl Spaces {
    /// The machine the start goes to refuses a named mode where it does not
    /// define it.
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
        && !fit::requires_repository(launch)?
        && !labels::names_item(launch)?)
}

#[cfg(test)]
mod tests;
