use anyhow::Result;
use shoal_protocol::{status::ReportedStatus, time::UnixTime};
use shoal_selectors::Selector;

use crate::cli::{
    args::space::StatusArgs,
    commands::progress,
    context::CommandContext,
    list_status::ListStatusStyle,
    output::{Palette, Style},
    text::Text,
};

pub(super) fn show(ctx: &CommandContext<StatusArgs>, reported: ReportedStatus) -> Result<()> {
    let palette = Palette::stdout(ctx.json);
    ctx.show(reported, |reported| out!("{}", text(reported, palette)))
}

const POOLED: &str = "The first machine with room claims it, and records the space then";

fn text(reported: &ReportedStatus, palette: Palette) -> String {
    let mut text = Text::default();
    let out = &mut text;
    let space = &reported.space.space;
    writeln!(
        out,
        "{}  {}",
        palette.paint(Style::Heading, &space.name),
        palette.paint(space.status.style(), space.status.label())
    );
    match reported.pooled {
        true => writeln!(out, "Machine:       none yet, it waits in the hub's pool"),
        false => writeln!(out, "Machine:       {}", reported.machine.label()),
    }
    writeln!(out, "Number:        {}", Selector::from(space.number));
    if let Some(repository) = &space.repository {
        writeln!(out, "Repository:    {}", repository.name);
    }
    if let Some(mode) = &space.mode {
        writeln!(out, "Mode:          {mode}");
    }
    if !space.parent.is_root() {
        writeln!(out, "Parent:        {}", space.parent);
    }
    progress::render_section(out, space.progress.as_ref(), palette);
    for thread in &space.threads {
        writeln!(
            out,
            "Thread {}:  {}",
            thread.number.thread(),
            thread.one_line()
        );
    }
    for request in &space.approvals {
        let about = crate::cli::commands::approvals::about(request);
        writeln!(out, "Approval {}:  {about}", request.number.approval());
    }
    let note = match reported.pooled {
        true if space.status == shoal_protocol::list_status::ListStatus::Stopped => {
            "Resume this start before a machine can claim it".to_owned()
        }
        true if space
            .progress
            .as_ref()
            .is_some_and(|progress| progress.blocked()) =>
        {
            "A machine can bid once these blockers clear".to_owned()
        }
        true => POOLED.to_owned(),
        false => format!(
            "{}; this is what it last reported",
            reported.machine.offline(UnixTime::now())
        ),
    };
    writeln!(out, "{}", palette.paint(Style::Muted, &note));
    text.into_string()
}

#[cfg(test)]
mod tests;
