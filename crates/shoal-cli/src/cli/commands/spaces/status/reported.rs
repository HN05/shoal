//! The status of a space whose machine is offline, as that machine last
//! reported it.
use anyhow::Result;
use shoal_protocol::{status::ReportedStatus, time::UnixTime};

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
    writeln!(out, "Machine:       {}", reported.machine.label());
    writeln!(out, "Number:        {}", space.number);
    writeln!(out, "Kind:          {}", space.kind());
    if let Some(repository) = &space.repository {
        writeln!(out, "Repository:    {}", repository.name);
    }
    if let Some(mode) = &space.mode {
        writeln!(out, "Mode:          {mode}");
    }
    if let Some(parent) = &space.parent {
        writeln!(out, "Parent:        {parent}");
    }
    progress::render_section(out, space.progress.as_ref(), palette);
    for thread in &space.threads {
        writeln!(out, "Thread {}:  {}", thread.number, thread.one_line());
    }
    for request in &space.approvals {
        let about = crate::cli::commands::approvals::about(request);
        writeln!(out, "Approval {}:  {about}", request.number);
    }
    let note = format!(
        "{}; this is what it last reported",
        reported.machine.offline(UnixTime::now())
    );
    writeln!(out, "{}", palette.paint(Style::Muted, &note));
    text.into_string()
}
