mod decoder;
mod handshake;
mod recovery;
#[cfg(test)]
mod tests;

use std::{path::Path, time::Duration};

use backon::{BackoffBuilder as _, ExponentialBuilder};
use futures_util::{SinkExt as _, StreamExt as _};
use tokio::{
    sync::{mpsc, oneshot},
    task::JoinHandle,
};
use tokio_tungstenite::tungstenite::{
    Bytes, Message,
    protocol::{CloseFrame, frame::coding::CloseCode},
};

pub use decoder::{Metadata, Resize, Theme};
pub use handshake::{RejectReason, Ticket};

use crate::{
    BlockRef, Error, Result,
    control::Control,
    socket::{self, Socket},
};
use decoder::{Decoder, Piece};
use handshake::{Answer, Welcome};
use recovery::{Failure, Stage, Step};

pub(crate) const PATH: &str = "/api/data";
pub(crate) const SUBPROTOCOL: &str = "rex.data.terminal.v1";
pub(crate) const TERMINAL: &str = "terminal";
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
const CLOSE_TIMEOUT: Duration = Duration::from_secs(2);
const BUFFERED_EVENTS: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StreamEvent {
    Snapshot {
        snapshot: Vec<u8>,
        history: History,
    },
    Output(Vec<u8>),
    Metadata(Metadata),
    /// The stream ended. No event follows.
    Ended(End),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum History {
    Initial,
    /// The stream could not resume, so this snapshot replaces the terminal's earlier content.
    Replaced,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    BlockClosed,
    Finished,
    /// A new server process took over, and the block may have ended with the previous one.
    ServerRestarted,
}

/// One block's terminal stream. It resumes or restarts on its own after a lost connection and
/// never sends input.
pub struct BlockStream {
    events: mpsc::Receiver<Result<StreamEvent>>,
    task: JoinHandle<()>,
    #[cfg(feature = "test-support")]
    interrupts: mpsc::Sender<Interrupt>,
}

/// Asks the stream's task to drop its connection and answers once it has.
type Interrupt = oneshot::Sender<()>;

impl BlockStream {
    /// Attaches the control client to the block's session and opens the stream. It uses
    /// `ticket`, such as one from a bootstrap, and asks for a new one when that has expired or
    /// was used. Rex takes the snapshot after it accepts the stream, so the snapshot may already
    /// hold output that followed this call.
    pub async fn open(control: &Control, block: BlockRef, ticket: Option<Ticket>) -> Result<Self> {
        control.attach(&block.session).await?;
        let instance = control.server_instance(HANDSHAKE_TIMEOUT).await?;
        let opened = match ticket {
            Some(ticket) => match connect(control.socket(), handshake::hello(&ticket)).await {
                Err(Failure::Rejected(RejectReason::UnknownTicket)) => {
                    open_with_new_ticket(control, &block).await
                }
                opened => opened,
            },
            None => open_with_new_ticket(control, &block).await,
        };
        let (socket, welcome) = opened.map_err(Failure::into_error)?;
        let streamer = Streamer {
            control: control.clone(),
            block,
            instance,
            socket: Some(socket),
            decoder: Decoder::new(welcome.nonce),
            welcome,
            history: History::Initial,
        };
        let (sender, events) = mpsc::channel(BUFFERED_EVENTS);
        let interrupts = mpsc::channel(1);
        let task = tokio::spawn(streamer.run(sender, interrupts.1));
        Ok(Self {
            events,
            task,
            #[cfg(feature = "test-support")]
            interrupts: interrupts.0,
        })
    }

    /// The next event. Fails with [`Error::StreamEnded`] after the stream ended or failed.
    pub async fn next(&mut self) -> Result<StreamEvent> {
        self.events.recv().await.unwrap_or(Err(Error::StreamEnded))
    }

    /// Ends the stream. The block, its program and other viewers continue.
    pub async fn detach(mut self) {
        self.events.close();
        let _ = (&mut self.task).await;
    }

    /// Drops the data connection without a close frame, as a lost network would, and returns once
    /// it is closed. Bytes the server sent that the stream has not read are lost, and then the
    /// server refuses the resume.
    #[cfg(feature = "test-support")]
    pub async fn drop_connection(&self) -> Result<()> {
        let (dropped, closed) = oneshot::channel();
        (self.interrupts.send(dropped).await).map_err(|_| Error::StreamEnded)?;
        closed.await.map_err(|_| Error::StreamEnded)
    }
}

struct Streamer {
    control: Control,
    block: BlockRef,
    instance: String,
    socket: Option<Socket>,
    welcome: Welcome,
    decoder: Decoder,
    history: History,
}

enum Wake {
    Detached,
    Interrupted(Interrupt),
    Read(Result<Bytes, Failure>),
}

/// The server keeps a dropped stream for its retention window, so recovery stops there.
fn recovery_delays(retention: Duration) -> ExponentialBuilder {
    ExponentialBuilder::new()
        .with_min_delay(Duration::from_millis(50))
        .with_max_delay(Duration::from_secs(2))
        .with_jitter()
        .without_max_times()
        .with_total_delay(Some(retention))
}

impl Streamer {
    async fn run(
        mut self,
        events: mpsc::Sender<Result<StreamEvent>>,
        mut interrupts: mpsc::Receiver<Interrupt>,
    ) {
        let mut pieces = Vec::new();
        loop {
            let socket = self.socket.as_mut().expect("a streaming connection");
            let wake = tokio::select! {
                () = events.closed() => Wake::Detached,
                Some(dropped) = interrupts.recv() => Wake::Interrupted(dropped),
                read = read_binary(socket) => Wake::Read(read),
            };
            let failure = match wake {
                Wake::Detached => return self.close().await,
                Wake::Interrupted(dropped) => {
                    self.socket = None;
                    let _ = dropped.send(());
                    Failure::Dropped
                }
                Wake::Read(Ok(bytes)) => match self.decoder.feed(&bytes, &mut pieces) {
                    Ok(()) => {
                        for piece in pieces.drain(..) {
                            if events.send(Ok(self.event(piece))).await.is_err() {
                                return self.close().await;
                            }
                        }
                        continue;
                    }
                    Err(error) => {
                        pieces.clear();
                        Failure::Corrupt(error)
                    }
                },
                Wake::Read(Err(failure)) => failure,
            };
            self.socket = None;
            let recovered = tokio::select! {
                () = events.closed() => return,
                recovered = self.recover(failure) => recovered,
            };
            match recovered {
                Ok(None) => {}
                Ok(Some(end)) => {
                    let _ = events.send(Ok(StreamEvent::Ended(end))).await;
                    return;
                }
                Err(error) => {
                    let _ = events.send(Err(error)).await;
                    return;
                }
            }
        }
    }

    fn event(&self, piece: Piece) -> StreamEvent {
        match piece {
            Piece::Snapshot(snapshot) => StreamEvent::Snapshot {
                snapshot,
                history: self.history,
            },
            Piece::Output(output) => StreamEvent::Output(output),
            Piece::Metadata(metadata) => StreamEvent::Metadata(metadata),
        }
    }

    /// Returns the end of the stream, or none once it continues on a new connection.
    async fn recover(&mut self, failure: Failure) -> Result<Option<End>> {
        let mut delays = recovery_delays(self.welcome.retention).build();
        let mut step = recovery::next_step(Stage::Streaming, &failure);
        let mut last = failure;
        loop {
            let (stage, attempt) = match step {
                Step::End(end) => return Ok(Some(end)),
                Step::Fail => return Err(last.into_error()),
                Step::Resume => (Stage::Resuming, self.resume().await),
                Step::Restart => (Stage::Opening, self.restart().await),
            };
            let Err(failure) = attempt else {
                return Ok(None);
            };
            step = recovery::next_step(stage, &failure);
            last = failure;
            if matches!(step, Step::Resume | Step::Restart) {
                let Some(delay) = delays.next() else {
                    return Err(Error::StreamLost(Box::new(last.into_error())));
                };
                tokio::time::sleep(delay).await;
            }
        }
    }

    async fn resume(&mut self) -> Result<(), Failure> {
        self.ensure_same_server().await?;
        let message = handshake::resume(&self.welcome.token, self.decoder.received());
        let (socket, welcome) = connect(self.control.socket(), message).await?;
        if welcome.nonce != self.welcome.nonce {
            return Err(Failure::Corrupt(Error::protocol(
                "the resumed stream has another channel nonce",
            )));
        }
        self.socket = Some(socket);
        self.welcome = welcome;
        Ok(())
    }

    async fn restart(&mut self) -> Result<(), Failure> {
        self.ensure_same_server().await?;
        let (socket, welcome) = open_with_new_ticket(&self.control, &self.block).await?;
        self.socket = Some(socket);
        self.decoder = Decoder::new(welcome.nonce);
        self.welcome = welcome;
        self.history = History::Replaced;
        Ok(())
    }

    /// Waits for the control client's fresh snapshot, which also tells whether the server
    /// process that holds the stream still runs.
    async fn ensure_same_server(&self) -> Result<(), Failure> {
        let instance = (self.control)
            .server_instance(self.welcome.retention)
            .await
            .map_err(Failure::Control)?;
        if instance != self.instance {
            return Err(Failure::ServerRestarted);
        }
        Ok(())
    }

    /// A close with status 1000 ends the stream on the server.
    async fn close(mut self) {
        let Some(mut socket) = self.socket.take() else {
            return;
        };
        let frame = CloseFrame {
            code: CloseCode::Normal,
            reason: "".into(),
        };
        let closing = async {
            socket.close(Some(frame)).await?;
            while socket.next().await.transpose()?.is_some() {}
            Ok::<_, Error>(())
        };
        let _ = tokio::time::timeout(CLOSE_TIMEOUT, closing).await;
    }
}

async fn open_with_new_ticket(
    control: &Control,
    block: &BlockRef,
) -> Result<(Socket, Welcome), Failure> {
    let ticket = control
        .data_connect(block)
        .await
        .map_err(Failure::Control)?;
    connect(control.socket(), handshake::hello(&ticket)).await
}

async fn connect(server: &Path, message: Vec<u8>) -> Result<(Socket, Welcome), Failure> {
    let mut socket = match socket::open(server, PATH, SUBPROTOCOL).await {
        Ok(socket) => socket,
        Err(error @ Error::Connect { .. }) => return Err(Failure::Unreachable(error)),
        Err(_) => return Err(Failure::Dropped),
    };
    socket
        .send(Message::binary(message))
        .await
        .map_err(|_| Failure::Dropped)?;
    let answer = tokio::time::timeout(HANDSHAKE_TIMEOUT, read_binary(&mut socket))
        .await
        .map_err(|_| Failure::Dropped)??;
    match handshake::answer(&answer).map_err(Failure::Corrupt)? {
        Answer::Welcome(welcome) => Ok((socket, welcome)),
        Answer::Reject(reason) => Err(Failure::Rejected(reason)),
    }
}

async fn read_binary(socket: &mut Socket) -> Result<Bytes, Failure> {
    loop {
        match socket.next().await {
            Some(Ok(Message::Binary(bytes))) => return Ok(bytes),
            Some(Ok(Message::Close(frame))) => {
                return Err(Failure::Closed {
                    code: frame.as_ref().map_or(1005, |frame| frame.code.into()),
                    reason: frame
                        .map(|frame| frame.reason.to_string())
                        .unwrap_or_default(),
                });
            }
            Some(Ok(_)) => {}
            Some(Err(_)) | None => return Err(Failure::Dropped),
        }
    }
}
