//! `shoal internal events`: the integration stream, which never marks the
//! user's alerts read.
use crate::{
    cli::{args::internal::EventsArgs, context::CommandContext},
    client::events::Events,
    installed::{self, arguments::arguments_with},
};
use anyhow::Result;
use shoal_protocol::events::{EventCursor, EventItem};

pub(super) async fn run(
    ctx: &CommandContext<EventsArgs>,
    follow: bool,
    after: Option<EventCursor>,
) -> Result<i32> {
    let mut events = Events::open(&ctx.paths, after, follow).await?;
    loop {
        // The installed release follows on from the events this one printed.
        let cursor = events.cursor();
        installed::resume_with(move || arguments_with("--since", cursor));
        let next = events.next(&ctx.paths).await?;
        let Some(item) = next else {
            return Ok(0);
        };
        ctx.show(item, |item| match item {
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
