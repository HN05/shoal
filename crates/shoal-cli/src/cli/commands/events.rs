//! `shoal internal events`: the integration stream, which never marks the
//! user's alerts read.
use crate::{
    cli::{args::internal::EventsArgs, context::CommandContext},
    client::events::Events,
    installed::{Executable, arguments::arguments_with},
};
use anyhow::Result;
use shoal_protocol::events::{EventCursor, EventItem};

pub(super) async fn run(
    ctx: &CommandContext<EventsArgs>,
    follow: bool,
    after: Option<EventCursor>,
) -> Result<i32> {
    let executable = Executable::current();
    let mut events = Events::open(&ctx.paths, after, follow).await?;
    loop {
        let next = events.next(&ctx.paths).await.map_err(|error| {
            let cursor = events.cursor();
            executable.resume_or(error, || arguments_with("--since", cursor))
        })?;
        let Some(item) = next else {
            return Ok(0);
        };
        ctx.show(&item, |item| match item {
            EventItem::Event(event) => {
                outln!(
                    "{} {} {}",
                    event.id,
                    event.details.kind(),
                    event.details.name
                )
            }
            EventItem::File(event) => {
                outln!(
                    "{} {} {}",
                    event.id,
                    event.details.kind,
                    event.details.file.name
                )
            }
            EventItem::Shoal(event) => outln!("{} {}", event.id, event.details.kind),
            EventItem::Gap {
                after,
                oldest_id,
                latest_id,
            } => outln!(
                "event gap after {after}; retained events start at {oldest_id} (latest {latest_id})"
            ),
        })?;
    }
}
