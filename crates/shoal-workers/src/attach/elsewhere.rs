//! The space's machine's side of `shoal attach` from another machine or a
//! device.
use shoal_selectors::Selector;
use std::{
    io::Write as _,
    os::fd::{FromRawFd as _, OwnedFd},
};

use anyhow::{Context as _, Result};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::attaching::{AttachReport, ChosenSession, Viewer};

use super::{
    Attaching, Target,
    sessions::{Moved, Steps},
};
use crate::{
    caller::Caller,
    terminal::{self, Elsewhere, Session},
};

/// Attach this terminal, which `viewer` views from another machine, to a
/// session of `space`, as `shoal attach` would on `machine`, this one.
/// Reports to the descriptor `report` the session it chose, then whether
/// that session still runs once the viewer left it.
///
/// A viewer that follows a queue entry's start waits for that entry's agent
/// here, as `queue start --attach` does on this machine.
///
/// A session that ends as its agent moves to a new place gives way to the
/// agent's next, which is reported as chosen in turn. One that ends as a
/// move takes the space to another joined machine reports that machine,
/// where the viewer attaches anew. An agent served over
/// ACP shows its conversation, which no session is chosen for. Attaching again after
/// a lost connection finds the session at the place it names, without
/// waking or restoring its agent a second time.
pub async fn for_viewer(
    caller: Caller<'_>,
    space: SpaceId,
    viewer: Viewer,
    machine: String,
    report: i32,
    attaching: &impl Attaching,
) -> Result<i32> {
    let paths = caller.paths;
    // SAFETY: the daemon opened `report` for this process alone.
    let mut report = std::fs::File::from(unsafe { OwnedFd::from_raw_fd(report) });
    let target = Target::by_id(paths, space).await?;
    super::report_attach(paths, &target).await?;
    let steps = Steps {
        paths,
        env: caller.env,
        attaching,
    };
    let named = viewer.session.as_deref();
    if viewer.again.is_none() && target.shows_conversation(paths, named).await? {
        send_report(&mut report, &AttachReport::Conversation)?;
        steps.show_conversation(&target).await?;
        send_report(&mut report, &AttachReport::Left { open: true })?;
        return Ok(0);
    }
    let (mut target, mut session) = match (&viewer.again, &viewer.started) {
        (Some(place), _) => super::sessions::session_again(paths, target, place).await?,
        (None, Some(entry)) => steps.started_session(entry).await?,
        (None, None) => {
            let sessions = target.sessions(paths).await?;
            let named = viewer.session.clone();
            match steps.first_session(target, named, sessions).await? {
                Moved::Here(target, session) => (target, *session),
                Moved::Elsewhere { machine } => return report_moved(&mut report, machine),
            }
        }
    };
    let open = loop {
        let shown = (&target, &session);
        if show_chosen(&mut report, shown, &viewer, (&machine, caller.env)).await? {
            break true;
        }
        match steps.moved_session(target).await? {
            Some(Moved::Here(moved, next)) => (target, session) = (moved, *next),
            Some(Moved::Elsewhere { machine }) => return report_moved(&mut report, machine),
            None => break false,
        }
    };
    send_report(&mut report, &AttachReport::Left { open })?;
    Ok(0)
}

/// Report `session` of `target` as chosen on `report`, then show it to
/// `viewer` from `machine`, this one, from this process, which inherited
/// `env`, until they leave it; whether it still runs then.
async fn show_chosen(
    report: &mut std::fs::File,
    (target, session): (&Target, &Session),
    viewer: &Viewer,
    (machine, env): (&str, &crate::env::Environment),
) -> Result<bool> {
    let chosen = ChosenSession {
        name: session.name.clone(),
        place: session.place.clone(),
    };
    send_report(report, &AttachReport::Chosen(chosen))?;
    let shown = Elsewhere {
        machine,
        app: viewer.terminal.app(session.place.host),
        env,
    };
    terminal::show_elsewhere(
        &Selector::from(target.number()).to_string(),
        session,
        &shown,
    )
    .await
}

/// Report that a move took the space to `machine`, where the viewer
/// attaches anew, which ends this attach.
fn report_moved(report: &mut std::fs::File, machine: String) -> Result<i32> {
    send_report(report, &AttachReport::Moved { machine })?;
    Ok(0)
}

fn send_report(report: &mut std::fs::File, line: &AttachReport) -> Result<()> {
    writeln!(report, "{}", serde_json::to_string(line)?).context("report to the daemon")
}
