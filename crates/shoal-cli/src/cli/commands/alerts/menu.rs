//! The picker `shoal alert list` opens on a terminal.
use crate::cli::{args::coordination::AlertListArgs, context::CommandContext};
use anyhow::{Context as _, Result};

use super::{cells, withdraw};
use crate::{
    cli::{
        output::Palette,
        ui::{self, Key, KeyBindings, WidthLimit},
    },
    client::output::alerts::shown,
};
use shoal_protocol::{
    alerts::{Alert, ShownAlert},
    space_names::SpaceSelector,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum AlertAction {
    Print,
    Withdraw,
}

const BINDINGS: &[(Key, &str, AlertAction)] = &[
    (Key::Enter, "print", AlertAction::Print),
    (Key::Ctrl('w'), "withdraw", AlertAction::Withdraw),
];

pub(super) async fn choose(ctx: &CommandContext<AlertListArgs>, alerts: &[Alert]) -> Result<i32> {
    if alerts.is_empty() {
        outln!("No alerts");
        return Ok(0);
    }
    let picked = ui::pick_with_keys(ctx, "Alert> ", entries(alerts), KeyBindings(BINDINGS))?;
    let alert = (picked.id.parse::<usize>().ok())
        .and_then(|place| alerts.get(place))
        .context("picker returned an unknown alert")?;
    match picked.action {
        AlertAction::Print => {
            outln!("{}", shown(alert));
            Ok(0)
        }
        AlertAction::Withdraw => {
            let recipient = (alert.recipient.as_ref()).map(|to| SpaceSelector::id(&to.id));
            let shown = ShownAlert {
                seq: alert.seq,
                machine: (alert.machine.as_ref()).map(|machine| machine.id.clone()),
            };
            withdraw(ctx, alert.id, Some(shown), recipient).await
        }
    }
}

/// An entry for each of `alerts`, newest first, picked by its place in
/// `alerts`, since two machines' alerts may share a number.
fn entries(alerts: &[Alert]) -> ui::Entries {
    let now = crate::time::UnixTime::now();
    let newest: Vec<(usize, &Alert)> = alerts.iter().enumerate().rev().collect();
    let rows = newest.iter().map(|(_, alert)| cells(alert, now)).collect();
    let limit = ui::picker_width().map(|width| WidthLimit { column: 4, width });
    let labels = ui::aligned_to(rows, Palette::picker(), limit);
    (newest.iter().map(|(place, _)| place.to_string()))
        .zip(labels)
        .collect()
}

#[cfg(test)]
mod tests;
