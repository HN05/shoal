//! `shoal internal change`: the hook an agent runs around its tool calls to
//! report what each edits.
use anyhow::Result;
use shoal_protocol::edits::Edit;

use crate::{agents::integration, ai::IntegrationKind, client::connection::CommandPaths};

/// Report what the tool call in the hook event on stdin changed, as the
/// agent's `integration` names it. Print the edits Shoal could not tell
/// were the agent's, as context for it.
pub async fn report(paths: &CommandPaths, integration: IntegrationKind) -> Result<i32> {
    let Some(event) = super::input::event() else {
        return Ok(0);
    };
    let Some(edit) = self::integration(integration).tool_edit(&event) else {
        return Ok(0);
    };
    let mixed = crate::client::edits::record(paths, edit).await?;
    if !mixed.is_empty() {
        let context = question(&mixed);
        shoal_core::outln!("{}", super::output(&event.to_string(), &context));
    }
    Ok(0)
}

/// What the agent is asked about the `mixed` edits: whether it made them.
/// Nothing waits on the answer.
fn question(mixed: &[Edit]) -> String {
    let mut text = String::from(
        "Someone else changed these files while your command ran, so Shoal cannot tell whether these edits are yours:",
    );
    for edit in mixed {
        text.push_str(&format!("\n  {} {}", edit.number, edit.place()));
    }
    let numbers: Vec<String> = mixed.iter().map(|edit| edit.number.to_string()).collect();
    text.push_str(&format!(
        "\nRun `shoal changes claim {}` with those you made and `shoal changes unclaim` with the others; unanswered ones stay uncertain.",
        numbers.join(" ")
    ));
    text
}
