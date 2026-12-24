use shoal_core::test_support::stalls;
use shoal_core::test_support::stalls::guard;
use std::time::Duration;

use anyhow::{Context as _, Result, bail, ensure};
use backon::{ExponentialBuilder, Retryable};
use serde_json::json;
use shoal_rex::{
    BlockRef, SessionId,
    control::{
        Claim, ClientInfo, ClientKind, Control, Event, EventScope, Origin, OwnerChange,
        SessionEvent, Subscription, Update, Updates,
    },
    data::{BlockStream, End, History, Metadata, StreamEvent, Ticket},
};

use crate::managed_rex::fixture::{self, Pinned, request};

const WAIT: Duration = Duration::from_secs(30);

struct Fixture {
    server: Pinned,
}

struct Viewer {
    control: Control,
    updates: Updates,
}

/// What a stream delivered: its output joined, and every other event in order.
#[derive(Default)]
struct Seen {
    output: Vec<u8>,
    events: Vec<StreamEvent>,
}

impl Seen {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.output).into_owned()
    }
}

impl Fixture {
    async fn new_shell(&self, label: &str) -> Result<BlockRef> {
        fixture::new_block(&self.server.endpoint, label, &["/bin/sh"]).await
    }

    async fn viewer(&self, session: &SessionId) -> Result<Viewer> {
        let client = ClientInfo {
            kind: ClientKind::Other,
            name: "shoal-test".into(),
            version: "0".into(),
        };
        let subscription = Subscription {
            scope: EventScope::Session,
            sessions: vec![session.clone()],
            terminal_tickets: false,
        };
        let (control, mut updates) =
            Control::connect(&self.server.endpoint.socket, client, subscription).await?;
        let update = updates.next().await.context("no snapshot")?;
        ensure!(
            matches!(&update, Update::Snapshot(snapshot) if snapshot.origin == Origin::Connected),
            "{update:?}"
        );
        Ok(Viewer { control, updates })
    }

    async fn restart(&self) -> Result<()> {
        let server = &self.server;
        request(&server.endpoint, &["server", "stop"]).await?;
        let start_delays = ExponentialBuilder::new()
            .with_min_delay(Duration::from_millis(25))
            .with_max_delay(Duration::from_secs(1))
            .with_max_times(60);
        (|| fixture::start(&server.state, &server.binary, &server.env))
            .retry(start_delays)
            .await
            .context("the server did not start again")?;
        Ok(())
    }
}

impl Viewer {
    async fn until(&mut self, wanted: impl Fn(&Update) -> bool) -> Result<Update> {
        let waiting = async {
            loop {
                match self.updates.next().await {
                    Some(update) if wanted(&update) => return Ok(update),
                    Some(Update::Closed(error)) => bail!("the control client closed: {error}"),
                    Some(_) => {}
                    None => bail!("the updates ended"),
                }
            }
        };
        guard("the update", waiting).await
    }
}

async fn read_until(stream: &mut BlockStream, done: impl Fn(&Seen) -> bool) -> Result<Seen> {
    let mut seen = Seen::default();
    let reading = async {
        while !done(&seen) {
            match stream.next().await? {
                StreamEvent::Output(output) => seen.output.extend(output),
                event => seen.events.push(event),
            }
        }
        Ok::<_, shoal_rex::Error>(())
    };
    match stalls::within(WAIT, reading).await {
        Some(read) => read?,
        None => bail!(
            "the stream stopped before the expected output. Output: {}, events: {:?}",
            seen.text(),
            seen.events
        ),
    }
    Ok(seen)
}

/// Opens a stream of `block` and reads it through its snapshot, returning the snapshot's history.
async fn open_stream(
    control: &Control,
    block: &BlockRef,
    ticket: Option<Ticket>,
) -> Result<(BlockStream, History)> {
    let mut stream = BlockStream::open(control, block.clone(), ticket).await?;
    let opened = read_until(&mut stream, |seen| !snapshots(seen).is_empty()).await?;
    let history = *snapshots(&opened).first().context("no snapshot")?;
    Ok((stream, history))
}

fn printed(marker: &str) -> impl Fn(&Seen) -> bool {
    move |seen: &Seen| seen.text().contains(marker)
}

/// A command that prints `first` and `second` joined. The terminal echoes the command with a
/// space between them, so only the program's output contains the marker.
fn print(first: &str, second: &str) -> String {
    format!("printf '%s%s\\n' {first} {second}\n")
}

const PAUSED: &str = "STREAM_PAUSED";
/// Prints [`PAUSED`] as the block's last output until a line arrives.
const PAUSE: &str = "printf '%s%s' STREAM _PAUSED; read go";
const CONTINUE: &str = "\n";

/// Reads to a [`PAUSE`], drops the connection there and lets the block continue. Rex refuses to
/// resume a stream when any byte it sent was not read, so nothing may be in flight at the drop.
async fn drop_while_paused(
    control: &Control,
    stream: &mut BlockStream,
    block: &BlockRef,
) -> Result<Seen> {
    let seen = read_until(stream, |seen| seen.output.ends_with(PAUSED.as_bytes())).await?;
    stream.drop_connection().await?;
    control.write(block, CONTINUE).await?;
    Ok(seen)
}

fn snapshots(seen: &Seen) -> Vec<History> {
    (seen.events.iter())
        .filter_map(|event| match event {
            StreamEvent::Snapshot { history, .. } => Some(*history),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn the_native_client_follows_and_streams_a_real_server() -> Result<()> {
    let Some(server) = fixture::pinned().await? else {
        return Ok(());
    };
    let fixture = Fixture { server };
    let block = fixture.new_shell("viewers").await?;
    let mut owner = fixture.viewer(&block.session).await?;
    let mut viewer = fixture.viewer(&block.session).await?;

    viewers_share_output_and_ownership(&mut owner, &mut viewer, &block).await?;
    let (mut stream, _) = open_stream(&owner.control, &block, None).await?;
    a_dropped_stream_resumes_without_duplicate_output(&owner, &mut stream, &block).await?;
    a_used_ticket_is_replaced_and_detaching_leaves_the_block(&fixture, &viewer, &block).await?;
    control_loss_refreshes_and_keeps_the_stream(&mut owner, &mut stream, &block).await?;
    closing_a_block_ends_its_stream(&fixture, &mut owner).await?;
    a_screen_larger_than_one_reply_is_read_in_parts(&fixture).await?;
    a_restarted_server_is_reported_as_new(&fixture, &mut owner, &mut stream).await
}

async fn viewers_share_output_and_ownership(
    owner: &mut Viewer,
    viewer: &mut Viewer,
    block: &BlockRef,
) -> Result<()> {
    let first = owner.control.client().context("the owner is connected")?;
    let second = viewer.control.client().context("the viewer is connected")?;
    owner.control.own_block(block, Claim::Take).await?;
    owner.control.resize(block, 100, 30).await?;
    let (mut owner_stream, _) = open_stream(&owner.control, block, None).await?;
    let (mut viewer_stream, history) = open_stream(&viewer.control, block, None).await?;
    assert_eq!(history, History::Initial);
    read_until(&mut viewer_stream, |seen| {
        seen.events.iter().any(|event| {
            matches!(event, StreamEvent::Metadata(Metadata::Resize(size)) if size.columns == 100)
        })
    })
    .await?;
    let size = viewer.control.terminal_size(block).await?;
    assert_eq!((size.columns, size.rows), (100, 30));
    assert_eq!(size.owner.as_ref(), Some(&first));

    owner
        .control
        .write(block, &print("SHARED", "_OUTPUT"))
        .await?;
    read_until(&mut owner_stream, printed("SHARED_OUTPUT")).await?;
    read_until(&mut viewer_stream, printed("SHARED_OUTPUT")).await?;

    viewer.control.resize(block, 90, 20).await?;
    let held = viewer.control.own_block(block, Claim::Request).await?;
    assert_eq!(held.as_ref(), Some(&first));
    assert_eq!(viewer.control.terminal_size(block).await?.columns, 100);
    let passed = owner.control.disown_block(block).await?;
    assert_eq!(passed.as_ref(), Some(&second));
    owner
        .until(|update| {
            matches!(update, Update::Event { event: Event::Session {
                event: SessionEvent::BlockOwnerChanged { owner: Some(new), reason: OwnerChange::Disown, .. },
                ..
            }, .. } if *new == second)
        })
        .await?;
    read_until(&mut viewer_stream, |seen| {
        seen.events.iter().any(|event| {
            matches!(event, StreamEvent::Metadata(Metadata::Resize(size)) if size.columns == 90 && size.rows == 20)
        })
    })
    .await?;
    owner_stream.detach().await;
    viewer_stream.detach().await;
    Ok(())
}

async fn a_dropped_stream_resumes_without_duplicate_output(
    owner: &Viewer,
    stream: &mut BlockStream,
    block: &BlockRef,
) -> Result<()> {
    let numbered = format!(
        "i=1; while [ $i -le 200 ]; do printf 'RE%s_%s\\n' SUME $i; \
         if [ $i -eq 20 ]; then {PAUSE}; fi; \
         i=$((i+1)); sleep 0.01; done; printf '%s%s\\n' RESUME _DONE\n"
    );
    owner.control.write(block, &numbered).await?;
    let mut seen = drop_while_paused(&owner.control, stream, block).await?;
    let rest = read_until(stream, printed("RESUME_DONE")).await?;
    seen.output.extend(rest.output);
    seen.events.extend(rest.events);
    assert_eq!(snapshots(&seen), [], "a resume sends no snapshot");
    let text = seen.text();
    let numbers: Vec<u32> = text
        .split("RESUME_")
        .skip(1)
        .filter_map(|after| {
            let digits: String = after.chars().take_while(char::is_ascii_digit).collect();
            digits.parse().ok()
        })
        .collect();
    assert_eq!(numbers, (1..=200).collect::<Vec<_>>(), "{text}");
    Ok(())
}

async fn a_used_ticket_is_replaced_and_detaching_leaves_the_block(
    fixture: &Fixture,
    viewer: &Viewer,
    block: &BlockRef,
) -> Result<()> {
    let late = fixture.viewer(&block.session).await?;
    let ticket = late.control.data_connect(block).await?;
    let first = BlockStream::open(&late.control, block.clone(), Some(ticket)).await?;
    first.detach().await;
    let (second, history) = open_stream(&late.control, block, Some(ticket)).await?;
    assert_eq!(history, History::Initial);
    second.detach().await;

    let blocks: shoal_rex::control::Reply<serde_json::Value> = (viewer.control)
        .call(
            "session.list_blocks",
            json!({ "session_id": block.session }),
        )
        .await?;
    let listed = blocks.value["blocks"].to_string();
    assert!(listed.contains(block.block.as_str()), "{listed}");
    let (mut watching, _) = open_stream(&viewer.control, block, None).await?;
    viewer
        .control
        .write(block, &print("STILL", "_RUNNING"))
        .await?;
    read_until(&mut watching, printed("STILL_RUNNING")).await?;
    watching.detach().await;
    Ok(())
}

async fn control_loss_refreshes_and_keeps_the_stream(
    owner: &mut Viewer,
    stream: &mut BlockStream,
    block: &BlockRef,
) -> Result<()> {
    owner.control.drop_connection();
    owner
        .until(|update| {
            matches!(update, Update::Snapshot(snapshot) if snapshot.origin == Origin::Refreshed)
        })
        .await?;
    let command = format!("{PAUSE}; {}", print("AFTER", "_REFRESH"));
    owner.control.write(block, &command).await?;
    let mut seen = drop_while_paused(&owner.control, stream, block).await?;
    let rest = read_until(stream, printed("AFTER_REFRESH")).await?;
    seen.events.extend(rest.events);
    assert_eq!(snapshots(&seen), [], "the stream resumed");
    Ok(())
}

async fn closing_a_block_ends_its_stream(fixture: &Fixture, owner: &mut Viewer) -> Result<()> {
    let closing = fixture.new_shell("closing").await?;
    let mut stream = BlockStream::open(&owner.control, closing.clone(), None).await?;
    owner
        .control
        .call::<serde_json::Value>(
            "block.close",
            json!({ "session_id": closing.session, "block_id": closing.block }),
        )
        .await?;
    let seen = read_until(&mut stream, |seen| {
        matches!(seen.events.last(), Some(StreamEvent::Ended(_)))
    })
    .await?;
    assert_eq!(
        seen.events.last(),
        Some(&StreamEvent::Ended(End::BlockClosed))
    );
    owner
        .until(|update| {
            matches!(update, Update::Event { event: Event::Session {
                event: SessionEvent::BlockClosed { block }, ..
            }, .. } if *block == closing.block)
        })
        .await?;
    Ok(())
}

async fn a_restarted_server_is_reported_as_new(
    fixture: &Fixture,
    owner: &mut Viewer,
    stream: &mut BlockStream,
) -> Result<()> {
    fixture.restart().await?;
    owner
        .until(|update| {
            matches!(update, Update::Snapshot(snapshot) if snapshot.origin == Origin::ServerRestarted)
        })
        .await?;
    let seen = read_until(stream, |seen| {
        matches!(seen.events.last(), Some(StreamEvent::Ended(_)))
    })
    .await?;
    assert_eq!(
        seen.events.last(),
        Some(&StreamEvent::Ended(End::ServerRestarted))
    );
    Ok(())
}

/// Longer than the most one reply of `format` carries.
const LONG_SCREEN_BYTES: usize = 983_040;
const LONG_LINES: u32 = 12_000;

async fn a_screen_larger_than_one_reply_is_read_in_parts(fixture: &Fixture) -> Result<()> {
    let block = fixture.new_shell("long").await?;
    let viewer = fixture.viewer(&block.session).await?;
    let (mut stream, _) = open_stream(&viewer.control, &block, None).await?;
    let lines = format!(
        "awk 'BEGIN {{ for (i = 1; i <= {LONG_LINES}; i++) printf \"LINE %05d é界é界é界é界é界é界é界é界é界é界é界é界é界é界é界é界\\n\", i }}'; {}",
        print("LONG", "_DONE")
    );
    viewer.control.write(&block, &lines).await?;
    read_until(&mut stream, printed("LONG_DONE")).await?;
    stream.detach().await;
    let screen = viewer.control.screen(&block).await?;
    ensure!(screen.len() > LONG_SCREEN_BYTES, "{} bytes", screen.len());
    let lines: Vec<(u32, &str)> = screen
        .split("LINE ")
        .filter_map(|after| Some((after.get(..5)?.parse().ok()?, after.lines().next()?)))
        .collect();
    let first = lines.first().context("no lines")?.0;
    let numbers: Vec<u32> = lines.iter().map(|(number, _)| *number).collect();
    assert_eq!(numbers, (first..=LONG_LINES).collect::<Vec<_>>());
    for (number, line) in lines {
        assert_eq!(line.matches("é界").count(), 16, "line {number}: {line:?}");
    }
    Ok(())
}
