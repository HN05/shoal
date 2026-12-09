//! A start whose `--machine` names this machine, which starts here.
use shoal_protocol::reach::Question;
use shoal_protocol::{hub::directory::HubView, launches::Launch, model::HiddenSpaces};

use crate::cli::context::Context;

/// While the hub's machines cannot be read, the launch keeps the name for
/// the daemon to resolve.
pub(super) async fn settle(ctx: &Context, launch: &mut Launch) {
    if launch.machine.is_none() {
        return;
    }
    let everywhere =
        crate::client::spaces::everywhere(&ctx.paths, false, HiddenSpaces::Left, Question::Control)
            .await;
    if let Some(view) = everywhere.ok().and_then(|everywhere| everywhere.elsewhere) {
        keep_here(launch, &view);
    }
}

/// A launch that names this machine names none and needs this machine, so
/// the hub places it nowhere else and this caller runs or attaches to its
/// agent as it does for any start here. A name `view` does not resolve
/// stays for the daemon to refuse.
fn keep_here(launch: &mut Launch, view: &HubView) {
    let Some(named) = &launch.machine else {
        return;
    };
    let named = view.directory.named_machine(named);
    if named.is_ok_and(|machine| machine.id == view.machine) {
        launch.machine = None;
        launch.needs_this_machine = true;
    }
}

#[cfg(test)]
mod tests;
