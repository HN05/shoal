use anyhow::{Context as _, Result, bail};

use crate::{
    cli::{
        args::space::LogArgs,
        context::CommandContext,
        leaf::{Effect, LeafCommand},
        output::{Palette, Style},
        ui::{self, Fallback},
    },
    client::{
        connection::CommandPaths,
        log::{LogEvent, LogStream},
        output::Listing,
    },
};
use shoal_protocol::{
    hub::SelectedMachine,
    log::{LogEntry, LogFilter, LogTopic},
};

mod entries;

impl LeafCommand for LogArgs {
    const PATH: &'static [&'static str] = &["log"];
    const EFFECT: Effect = Effect::Read;
    type Output = Listing<Option<LogEntry>>;
}

pub(super) async fn run(ctx: &CommandContext<LogArgs>, args: LogArgs) -> Result<i32> {
    let LogArgs {
        machine,
        space,
        by_item,
        all,
        limit,
        follow,
    } = args;
    let space = match ui::given_space(ctx, space, by_item).await? {
        Some(space) => Some(ui::select_space(ctx, Some(space), Fallback::OwnSpace).await?),
        None if machine.is_some() => None,
        None => ui::space_here(ctx).await?,
    };
    let filter = if all {
        LogFilter::All
    } else {
        LogFilter::Entries
    };
    let mut printer = Printer::new(ctx, space.is_none());
    if follow {
        let topic = LogTopic {
            space,
            filter,
            limit,
        };
        return follow_log(ctx, topic, &mut printer).await;
    }
    let entries = crate::client::log::log(&ctx.paths, space, filter, limit).await?;
    for entry in &entries {
        printer.print(entry)?;
    }
    if entries.is_empty() && (!ctx.json || machine.is_some()) {
        ctx.show_listing(ctx.paths.listing_machine(), None::<LogEntry>, |_| {
            outln!("No entries")
        })?;
    }
    Ok(0)
}

async fn follow_log(
    ctx: &CommandContext<LogArgs>,
    topic: LogTopic,
    printer: &mut Printer<'_>,
) -> Result<i32> {
    let mut stream = LogStream::open(ctx.paths.clone(), topic).await?;
    let machine = ctx.paths.listing_machine();
    loop {
        printer.print(&next_entry(&mut stream, machine).await?)?;
    }
}

async fn next_entry(
    stream: &mut LogStream<CommandPaths>,
    machine: Option<&SelectedMachine>,
) -> Result<LogEntry> {
    let Some(machine) = machine else {
        return stream.next().await;
    };
    let event = stream
        .next_event()
        .await
        .with_context(|| format!("follow the log on machine {}", machine.name))?;
    match event {
        LogEvent::Entry(entry) => Ok(entry),
        LogEvent::Disconnected => bail!(
            "lost the log connection to machine {}. Run the command again after reconnecting",
            machine.name
        ),
    }
}

/// The width space names are padded to in Shoal's log, which a longer name
/// exceeds.
const SPACE_WIDTH: usize = 24;

struct Printer<'a> {
    ctx: &'a CommandContext<LogArgs>,
    spaces: bool,
    palette: Palette,
    date: Option<String>,
    headed: bool,
}

impl<'a> Printer<'a> {
    fn new(ctx: &'a CommandContext<LogArgs>, spaces: bool) -> Self {
        Self {
            ctx,
            spaces,
            palette: Palette::stdout(ctx.json),
            date: None,
            headed: false,
        }
    }

    fn print(&mut self, entry: &LogEntry) -> Result<()> {
        let machine = self.ctx.paths.listing_machine();
        if !self.headed && !self.ctx.json {
            super::listing_machine::heading(machine);
        }
        self.headed = true;
        self.ctx
            .show(Listing::new(machine, Some(entry.clone())), |_| {
                self.print_text(entry)
            })
    }

    fn print_text(&mut self, entry: &LogEntry) {
        let stamp = entry.created_at().local_minutes();
        let (date, time) = stamp.split_once(' ').unwrap_or(("", &stamp));
        if self.date.as_deref() != Some(date) {
            if self.date.is_some() {
                outln!();
            }
            outln!("{}", self.palette.paint(Style::Heading, date));
            self.date = Some(date.to_owned());
        }
        let space = self.spaces.then(|| entries::space(entry));
        outln!("{}", line(time, space.as_deref(), entry, self.palette));
    }
}

/// One entry as a line of its own, stamped with its date and time.
pub(in crate::cli::commands) fn entry_line(entry: &LogEntry, palette: Palette) -> String {
    line(&entry.created_at().local_minutes(), None, entry, palette)
}

/// Space and label are padded to a fixed width, so lines printed apart still
/// align.
fn line(time: &str, space: Option<&str>, entry: &LogEntry, palette: Palette) -> String {
    let (label, details) = entries::describe(entry);
    let label = format!("{label:<width$}", width = entries::LABEL_WIDTH);
    let line = match space {
        Some(space) => format!(
            "{time}  {}  {label}  {details}",
            shoal_text::pad(space, SPACE_WIDTH)
        ),
        None => format!("{time}  {label}  {details}"),
    };
    let line = line.trim_end();
    // Every event shows those the log leaves out dimmed.
    match entry.is_entry() {
        true => line.to_owned(),
        false => palette.paint(Style::Muted, line),
    }
}
