use crate::cli::{context::CommandContext, leaf::Prints};
use anyhow::Result;
use shoal_protocol::{edits::EditDiff, protocol::EditFilter, threads::ThreadNumber};

use crate::{
    cli::output::{Palette, Style},
    client::edits,
};

pub(in crate::cli::commands) async fn thread<C: Prints<Vec<EditDiff>>>(
    ctx: &CommandContext<C>,
    thread: ThreadNumber,
    since: Option<u32>,
) -> Result<i32> {
    let filter = EditFilter {
        space: None,
        thread: Some(thread),
        since,
    };
    let diffs = edits::diffs(&ctx.paths, filter).await?;
    ctx.show(diffs, |diffs| {
        let palette = Palette::stdout(ctx.json);
        for line in lines(diffs, palette) {
            outln!("{line}");
        }
        if diffs.is_empty() {
            outln!("No edits for thread {thread}");
        }
    })?;
    Ok(0)
}

pub(in crate::cli::commands) fn lines(diffs: &[EditDiff], palette: Palette) -> Vec<String> {
    let mut lines = Vec::new();
    let mut file = None;
    for diff in diffs {
        let edit = &diff.edit;
        let path = (&edit.space.id, &edit.latest.path);
        if file != Some(path) {
            file = Some(path);
            let heading = format!("{} in {}", edit.latest.path, edit.space.label());
            lines.push(palette.paint(Style::Heading, heading));
        }
        match diff.patch() {
            Some(patch) => lines.extend(patch.lines().map(|line| painted(line, palette))),
            None => lines.push(format!(
                "edit {}: {}, {} bytes",
                edit.number,
                edit.kind,
                edit.size.unwrap_or_default()
            )),
        }
    }
    lines
}

fn painted(line: &str, palette: Palette) -> String {
    let style = match line.as_bytes().first() {
        Some(b'@') => Style::Muted,
        Some(b'+') => Style::Success,
        Some(b'-') => Style::Error,
        _ => return line.to_owned(),
    };
    palette.paint(style, line)
}
