//! `shoal internal edit`: the hook an agent runs around its tool calls to
//! report what each edits.
use anyhow::Result;
use shoal_protocol::edits::{Edit, LeftOut, MAX_SNAPSHOT_FILE_BYTES, RecordedToolEdit};

use crate::{agents::integration, ai::IntegrationKind, client::connection::CommandPaths};

/// Report what the tool call in the hook event on stdin changed, as the
/// agent's `integration` names it. Print, as context for the agent, the
/// edits Shoal could not tell were its own and the untracked files that
/// snapshots newly leave out.
pub async fn report(paths: &CommandPaths, integration: IntegrationKind) -> Result<i32> {
    let Some(event) = super::input::event() else {
        return Ok(0);
    };
    let Some(edit) = self::integration(integration).tool_edit(&event) else {
        return Ok(0);
    };
    let recorded = crate::client::edits::record(paths, edit).await?;
    if let Some(context) = context(&recorded) {
        shoal_core::outln!("{}", super::output(&event.to_string(), &context));
    }
    Ok(0)
}

fn context(recorded: &RecordedToolEdit) -> Option<String> {
    let question = (!recorded.mixed.is_empty()).then(|| question(&recorded.mixed));
    let left_out = (!recorded.left_out.is_empty()).then(|| left_out(&recorded.left_out));
    let parts: Vec<String> = question.into_iter().chain(left_out).collect();
    (!parts.is_empty()).then(|| parts.join("\n\n"))
}

/// What the agent is told about the untracked files no checkpoint keeps.
fn left_out(left_out: &LeftOut) -> String {
    let mut text = String::from(
        "Shoal's snapshots leave out these untracked files, so no checkpoint or restore of this workspace keeps them:",
    );
    for dir in &left_out.cache_dirs {
        text.push_str(&format!(
            "\n  {dir}/ (build output: it holds a CACHEDIR.TAG)"
        ));
    }
    for file in &left_out.large_files {
        let limit = MAX_SNAPSHOT_FILE_BYTES / (1024 * 1024);
        text.push_str(&format!("\n  {file} (over {limit} MiB)"));
    }
    text.push_str("\nAdd them to .gitignore if Git should ignore them too.");
    text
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
        "\nRun `shoal edits claim {}` with those you made and `shoal edits unclaim` with the others; unanswered ones stay uncertain.",
        numbers.join(" ")
    ));
    text
}

#[cfg(test)]
mod tests;
