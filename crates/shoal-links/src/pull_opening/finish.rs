use shoal_forge_types::items::item::Opened;
use shoal_protocol::alerts::AlertKind;
use shoal_protocol::links::OpenOutcome;
use shoal_protocol::protocol::operations::{Ended, Outcome};
use shoal_selectors::Selector;

use super::decide::{self, Ending};
use super::record::PullOpeningRecord;
use crate::daemon::Daemon;
use crate::operations::resumed::tell_caller;

/// What the operation of the opening of `record` ends with as `ending`
/// ended it, once the caller of one no caller follows has heard.
pub(super) async fn ended(
    daemon: &dyn Daemon,
    record: &PullOpeningRecord,
    ending: Ending,
) -> Ended {
    let end = decide::end(ending);
    if record.resumed {
        let space = daemon.spaces().find_space(&record.workspace).await;
        let number = space
            .ok()
            .flatten()
            .map(|space| Selector::from(space.number));
        let message = resumed_end(number, &end);
        tell_caller(daemon, &record.scope, AlertKind::PullOpeningEnded, message).await;
    }
    end
}

/// What the caller of a PR opening a restarted daemon resumed hears of its
/// end, the opening's workspace having `number` where it still exists.
fn resumed_end(number: Option<Selector>, end: &Ended) -> String {
    let workspace = number.map_or_else(
        || "a workspace that is gone".to_owned(),
        |number| format!("workspace {number}"),
    );
    let how = match end {
        Ended::Succeeded(outcome) => match &**outcome {
            Outcome::Opened(OpenOutcome::Opened(opened)) => opened_line(opened),
            Outcome::Opened(OpenOutcome::Proposed(proposed)) => format!(
                "proposed it as approval request {}",
                proposed.proposed.number.approval()
            ),
            _ => "ended".to_owned(),
        },
        Ended::Failed(failure) => {
            let reason = (failure.message()).map_or_else(|| failure.code().to_string(), Into::into);
            format!("failed: {reason}")
        }
    };
    format!("shoal pr open of {workspace}, which the daemon resumed after a restart, {how}")
}

fn opened_line(opened: &Opened) -> String {
    let did = if opened.created {
        "opened"
    } else {
        "linked the open PR"
    };
    let warnings: String = (opened.warnings.iter())
        .map(|warning| format!("\nWarning: {warning}"))
        .collect();
    format!("{did} {}{warnings}", opened.item.url)
}

#[cfg(test)]
mod tests;
