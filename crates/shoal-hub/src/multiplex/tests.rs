use std::{
    io,
    pin::Pin,
    task::{Context, Poll},
};

use shoal_protocol::hub::link::SILENCE;
use tokio::{
    io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _, DuplexStream, ReadBuf},
    sync::oneshot,
    task::JoinHandle,
};

use super::{Accepted, End, LinkStream, Multiplexer, OPEN_STREAMS, Side, multiplex};

/// One side of a link over memory, its driver running until the test ends.
struct Running {
    multiplexer: Multiplexer,
    accepted: Accepted,
    driver: JoinHandle<End>,
}

fn run(io: impl AsyncRead + AsyncWrite + Send + Unpin + 'static, side: Side) -> Running {
    let (multiplexer, accepted, driver) = multiplex(io, side);
    Running {
        multiplexer,
        accepted,
        driver: tokio::spawn(driver.run(std::future::pending())),
    }
}

/// Both sides of a link over memory: the hub's, then the member's.
fn linked() -> (Running, Running) {
    let (hub, member) = tokio::io::duplex(1 << 20);
    (run(hub, Side::Hub), run(member, Side::Member))
}

/// A stream `opener` opens and `accepter` accepts, as each side holds it,
/// once a first byte crossed.
async fn opened(opener: &Running, accepter: &mut Running) -> (LinkStream, LinkStream) {
    let mut ours = opener.multiplexer.open().await.unwrap();
    ours.write_all(b"!").await.unwrap();
    let mut theirs = accepter.accepted.next().await.unwrap();
    assert_eq!(theirs.read_u8().await.unwrap(), b'!');
    (ours, theirs)
}

#[tokio::test]
async fn a_stream_either_side_opens_carries_bytes_both_ways() {
    let (mut hub, mut member) = linked();
    let opened = [
        opened(&hub, &mut member).await,
        opened(&member, &mut hub).await,
    ];
    for (mut ours, mut theirs) in opened {
        theirs.write_all(b"answer").await.unwrap();
        let mut read = [0; 6];
        ours.read_exact(&mut read).await.unwrap();
        assert_eq!(&read, b"answer");
    }
}

#[tokio::test]
async fn a_slow_consumer_of_accepted_streams_holds_up_no_other_stream() {
    let (mut hub, member) = linked();
    // The member never takes the stream the hub opens, nor reads it.
    let mut unread = hub.multiplexer.open().await.unwrap();
    let flooding = tokio::spawn(async move { unread.write_all(&vec![0; 4 << 20]).await });
    let (mut ours, mut theirs) = opened(&member, &mut hub).await;
    // Past a stream's first window, so it goes as it is read.
    tokio::spawn(async move { theirs.write_all(&[1; 1 << 20]).await });
    let mut read = vec![0; 1 << 20];
    ours.read_exact(&mut read).await.unwrap();
    assert!(read.iter().all(|byte| *byte == 1));
    assert!(!flooding.is_finished());
}

/// Bytes over memory that fail with "the carrier broke" once told to.
struct Breakable {
    io: DuplexStream,
    broken: Option<oneshot::Receiver<()>>,
}

impl AsyncRead for Breakable {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        if let Some(broken) = &mut this.broken
            && Pin::new(broken).poll(cx).is_ready()
        {
            return Poll::Ready(Err(io::Error::other("the carrier broke")));
        }
        Pin::new(&mut this.io).poll_read(cx, buf)
    }
}

impl AsyncWrite for Breakable {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.get_mut().io).poll_write(cx, buf)
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().io).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().io).poll_shutdown(cx)
    }
}

#[tokio::test]
async fn a_connection_error_ends_every_open_stream_with_that_error() {
    let (hub, member) = tokio::io::duplex(1 << 20);
    let (breaking, broken) = oneshot::channel();
    let breakable = Breakable {
        io: member,
        broken: Some(broken),
    };
    let (mut hub, mut member) = (run(hub, Side::Hub), run(breakable, Side::Member));
    let (_, mut accepted) = opened(&hub, &mut member).await;
    let (mut opened_here, _) = opened(&member, &mut hub).await;
    breaking.send(()).unwrap();
    let End::Lost(error) = member.driver.await.unwrap() else {
        panic!("the link did not end as lost");
    };
    assert!(
        format!("{error:#}").contains("the carrier broke"),
        "{error:#}"
    );
    for stream in [&mut accepted, &mut opened_here] {
        let read = stream.read_u8().await.unwrap_err().to_string();
        assert!(read.contains("the carrier broke"), "{read}");
    }
    let opened = member.multiplexer.open().await.err().unwrap().to_string();
    assert!(opened.contains("the carrier broke"), "{opened}");
}

#[tokio::test(start_paused = true)]
async fn a_link_that_hears_nothing_for_its_silence_ends_as_lost() {
    let (ours, _silent) = tokio::io::duplex(1 << 16);
    let (_multiplexer, _accepted, driver) = multiplex(ours, Side::Member);
    let started = tokio::time::Instant::now();
    let End::Lost(error) = driver.run(std::future::pending()).await else {
        panic!("the link did not end as lost");
    };
    assert!(format!("{error:#}").contains("heard nothing"), "{error:#}");
    assert_eq!(started.elapsed(), SILENCE);
}

/// The hub's side of a link whose member accepts every stream, with
/// [`OPEN_STREAMS`] streams the hub opened, and the member's driver.
async fn at_capacity() -> (Running, Vec<LinkStream>, JoinHandle<End>) {
    let (hub, member) = linked();
    let Running {
        mut accepted,
        driver,
        ..
    } = member;
    tokio::spawn(async move {
        let mut kept = Vec::new();
        while let Some(stream) = accepted.next().await {
            kept.push(stream);
        }
    });
    let mut open = Vec::new();
    for _ in 0..OPEN_STREAMS {
        let mut stream = hub.multiplexer.open().await.unwrap();
        stream.write_all(b"!").await.unwrap();
        open.push(stream);
    }
    (hub, open, driver)
}

#[tokio::test]
async fn an_open_past_the_limit_waits_for_a_stream_to_end() {
    let (hub, mut open, _member) = at_capacity().await;
    let next = hub.multiplexer.open();
    tokio::pin!(next);
    tokio::select! {
        biased;
        _ = &mut next => panic!("an open past the limit did not wait"),
        () = tokio::task::yield_now() => {}
    }
    open.pop();
    next.await.unwrap();
}

#[tokio::test]
async fn an_open_waiting_for_a_slot_fails_once_the_link_ends() {
    let (hub, _open, member) = at_capacity().await;
    let next = hub.multiplexer.open();
    tokio::pin!(next);
    tokio::select! {
        biased;
        _ = &mut next => panic!("an open past the limit did not wait"),
        () = tokio::task::yield_now() => {}
    }
    member.abort();
    let error = next.await.err().unwrap().to_string();
    assert!(error.contains("closed the link"), "{error}");
}
