//! The mode a caller picks before the hub places its start, so placement
//! weighs the mode the start runs in. `docs/design/hub.md` (Policies) says
//! why.
use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::Result;
use shoal_protocol::launches::{
    Launch,
    settling::{Dialogue, ModeOption, OpenChoice, Starts},
};
use shoal_protocol::placement::snapshot::Mode;

use super::{mode::usual_first, picked::picked_item, repository::Chosen};
use crate::log;
use crate::scope::Caller;
use shoal_core::launches::fit;

impl Spaces {
    /// The modes the machines that fit the start report, for the caller to
    /// pick among, where [`picks_before_placement`] says so. None where no
    /// machine reports one or the hub cannot be asked, so the start goes on
    /// as before: the machine it goes to settles its mode.
    pub(super) async fn mode_before_placement(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        dialogue: &Dialogue,
        chosen: Option<&Chosen>,
        caller: &Caller,
    ) -> Result<Option<OpenChoice>> {
        if !picks_before_placement(launch, dialogue) {
            return Ok(None);
        }
        let Some(this) = daemon.machines().this_machine().await? else {
            return Ok(None);
        };
        let request = self.chosen_request(daemon, launch, chosen, caller, &this.id);
        let Some(mut request) = request.await.ok().flatten() else {
            return Ok(None);
        };
        request.skipped = dialogue.skipped.clone();
        let modes = match daemon.machines().open_modes(request).await {
            Ok(modes) => modes,
            Err(error) => {
                log!("could not ask the hub which modes its machines offer a start: {error:#}");
                return Ok(None);
            }
        };
        Ok(open_among(modes, fit::fit(launch)?))
    }
}

/// Whether the caller picks the start's mode before its placement: it
/// picks, and neither the start, a setup nor an item it picks later
/// settles the mode.
pub(super) fn picks_before_placement(launch: &Launch, dialogue: &Dialogue) -> bool {
    dialogue.answers.picks()
        && dialogue.starts == Starts::Agent
        && dialogue.placed.is_none()
        && launch.mode.is_none()
        && launch.setup.is_none()
        && picked_item(launch).is_none()
}

/// The mode choice among `modes`, the usual one for `fit` first; none
/// without a mode. A lone mode stays open too, since the caller's answer is
/// what names it in the later rounds.
fn open_among(modes: Vec<Mode>, fit: fit::ModeFit) -> Option<OpenChoice> {
    let options: Vec<ModeOption> = (modes.into_iter())
        .map(|mode| ModeOption {
            name: mode.name.into(),
            worktree: mode.worktree,
            repository: mode.repository,
        })
        .collect();
    (!options.is_empty()).then(|| OpenChoice::Mode {
        options: usual_first(options, fit),
    })
}

#[cfg(test)]
mod tests;
