use std::{
    cell::{Cell, RefCell},
    io,
    pin::Pin,
    rc::Rc,
    task::{Context, Poll},
};

use anyhow::{Context as _, Result, anyhow};
use futures_util::{Sink, Stream};
use js_sys::{ArrayBuffer, Uint8Array};
use tokio::sync::{mpsc, oneshot};
use wasm_bindgen::{JsCast as _, JsValue, closure::Closure};
use wasm_bindgen_futures::JsFuture;
use web_sys::{BinaryType, CloseEvent, Event, MessageEvent, RequestInit, Response, WebSocket};

use crate::gateway::relay::{Sent, Socket};

/// How a page reaches a gateway: the browser's `fetch` for the token
/// endpoint, and its WebSockets for the relay.
#[derive(Debug, Clone, Default)]
pub struct Web;

impl Web {
    pub fn new() -> Self {
        Self
    }

    /// The status and body of the answer to posting `form` to `url`.
    pub(super) async fn post_form(&self, url: &str, form: String) -> Result<(u16, Vec<u8>)> {
        let init = RequestInit::new();
        init.set_method("POST");
        init.set_body(&JsValue::from_str(&form));
        let headers = web_sys::Headers::new().map_err(js)?;
        (headers.set("Content-Type", "application/x-www-form-urlencoded")).map_err(js)?;
        init.set_headers(&headers);
        let request = web_sys::Request::new_with_str_and_init(url, &init).map_err(js)?;
        let global = js_sys::global().unchecked_into::<web_sys::WorkerGlobalScope>();
        let answered = JsFuture::from(global.fetch_with_request(&request)).await;
        let response: Response = (answered.map_err(js))
            .with_context(|| format!("could not reach the gateway at {url}"))?
            .unchecked_into();
        let body = JsFuture::from(response.array_buffer().map_err(js)?)
            .await
            .map_err(js)?;
        Ok((response.status(), Uint8Array::new(&body).to_vec()))
    }

    /// A WebSocket to the relay at `url`.
    pub(crate) async fn socket(&self, url: &str) -> Result<impl Socket + use<>> {
        BrowserSocket::open(url)
            .await
            .with_context(|| format!("could not reach the gateway's relay at {url}"))
    }
}

/// A browser's WebSocket as a [`Socket`]. Its handlers pass what arrives
/// to a channel, which ends once the WebSocket closes.
struct BrowserSocket {
    socket: WebSocket,
    received: mpsc::UnboundedReceiver<Result<Vec<u8>>>,
    /// The bytes received and not yet read.
    queued: Rc<Cell<usize>>,
    /// A send's wait for the browser's buffer to drain.
    draining: Option<gloo_timers::future::TimeoutFuture>,
    _handlers: Handlers,
}

/// The most bytes a send leaves unsent in the browser's buffer.
const MOST_UNSENT: usize = 4 * 1024 * 1024;

/// How often, in milliseconds, a waiting send looks whether the browser's
/// buffer drained.
const DRAIN_CHECK_MS: u32 = 20;

/// The most bytes received and not yet read. A browser's WebSocket cannot
/// hold back what arrives, so a connection whose reader falls this far
/// behind closes rather than fill the page's memory.
const MOST_QUEUED: usize = 16 * 1024 * 1024;

struct Handlers {
    _message: Closure<dyn FnMut(MessageEvent)>,
    _close: Closure<dyn FnMut(CloseEvent)>,
    _open: Closure<dyn FnMut(Event)>,
    _error: Closure<dyn FnMut(Event)>,
}

impl BrowserSocket {
    async fn open(url: &str) -> Result<Self> {
        let socket = WebSocket::new(url).map_err(js)?;
        socket.set_binary_type(BinaryType::Arraybuffer);
        let (sender, received) = mpsc::unbounded_channel();
        let sender = Rc::new(RefCell::new(Some(sender)));
        let (opened, opening) = oneshot::channel::<Result<()>>();
        let opened = Rc::new(RefCell::new(Some(opened)));
        let queued = Rc::new(Cell::new(0));
        let handlers = Handlers {
            _message: on_message(&socket, sender.clone(), queued.clone()),
            _close: on_close(&socket, sender),
            _open: on_open(&socket, opened.clone()),
            _error: on_error(&socket, opened),
        };
        // Built before the wait, so that a caller that goes meanwhile closes
        // the WebSocket and its handlers as it drops this.
        let opened = Self {
            socket,
            received,
            queued,
            draining: None,
            _handlers: handlers,
        };
        opening
            .await
            .context("the WebSocket went before it opened")??;
        Ok(opened)
    }
}

type Received = Rc<RefCell<Option<mpsc::UnboundedSender<Result<Vec<u8>>>>>>;
type Opened = Rc<RefCell<Option<oneshot::Sender<Result<()>>>>>;

/// Pass each binary message to `received`, counting its bytes in `queued`;
/// end the connection with an error once the reader falls
/// [`MOST_QUEUED`] bytes behind.
fn on_message(
    socket: &WebSocket,
    received: Received,
    queued: Rc<Cell<usize>>,
) -> Closure<dyn FnMut(MessageEvent)> {
    let closing = socket.clone();
    let handler = Closure::<dyn FnMut(MessageEvent)>::new(move |event: MessageEvent| {
        let Ok(bytes) = event.data().dyn_into::<ArrayBuffer>() else {
            return;
        };
        let bytes = Uint8Array::new(&bytes).to_vec();
        let mut received = received.borrow_mut();
        let Some(sender) = received.as_ref() else {
            return;
        };
        let total = queued.get() + bytes.len();
        if total > MOST_QUEUED {
            let behind = io::Error::new(
                io::ErrorKind::ConnectionReset,
                "the app fell too far behind in reading the gateway's relay",
            );
            let _ = sender.send(Err(behind.into()));
            received.take();
            let _ = closing.close();
            return;
        }
        queued.set(total);
        let _ = sender.send(Ok(bytes));
    });
    socket.set_onmessage(Some(handler.as_ref().unchecked_ref()));
    handler
}

fn on_close(socket: &WebSocket, received: Received) -> Closure<dyn FnMut(CloseEvent)> {
    let handler = Closure::<dyn FnMut(CloseEvent)>::new(move |_: CloseEvent| {
        received.borrow_mut().take();
    });
    socket.set_onclose(Some(handler.as_ref().unchecked_ref()));
    handler
}

fn on_open(socket: &WebSocket, opened: Opened) -> Closure<dyn FnMut(Event)> {
    let handler = Closure::<dyn FnMut(Event)>::new(move |_: Event| {
        if let Some(opened) = opened.borrow_mut().take() {
            let _ = opened.send(Ok(()));
        }
    });
    socket.set_onopen(Some(handler.as_ref().unchecked_ref()));
    handler
}

fn on_error(socket: &WebSocket, opened: Opened) -> Closure<dyn FnMut(Event)> {
    let handler = Closure::<dyn FnMut(Event)>::new(move |_: Event| {
        if let Some(opened) = opened.borrow_mut().take() {
            let _ = opened.send(Err(anyhow!("the browser could not open the WebSocket")));
        }
    });
    socket.set_onerror(Some(handler.as_ref().unchecked_ref()));
    handler
}

impl Stream for BrowserSocket {
    type Item = Result<Vec<u8>>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let next = self.received.poll_recv(cx);
        if let Poll::Ready(Some(Ok(bytes))) = &next {
            self.queued
                .set(self.queued.get().saturating_sub(bytes.len()));
        }
        next
    }
}

/// The browser buffers what a WebSocket sends, and says nothing when its
/// buffer drains, so a send waits, looking again every [`DRAIN_CHECK_MS`] milliseconds,
/// while [`MOST_UNSENT`] bytes wait unsent.
impl Sink<Sent> for BrowserSocket {
    type Error = anyhow::Error;

    fn poll_ready(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Result<()>> {
        loop {
            if (self.socket.buffered_amount() as usize) < MOST_UNSENT {
                self.draining = None;
                return Poll::Ready(Ok(()));
            }
            let draining = (self.draining)
                .get_or_insert_with(|| gloo_timers::future::TimeoutFuture::new(DRAIN_CHECK_MS));
            std::task::ready!(Pin::new(draining).poll(cx));
            self.draining = None;
        }
    }

    fn start_send(self: Pin<&mut Self>, sent: Sent) -> Result<()> {
        match sent {
            Sent::Token(token) => self.socket.send_with_str(token.expose()),
            Sent::Bytes(bytes) => self.socket.send_with_u8_array(&bytes),
        }
        .map_err(js)
    }

    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_close(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Result<()>> {
        Poll::Ready(self.socket.close().map_err(js))
    }
}

impl Drop for BrowserSocket {
    fn drop(&mut self) {
        self.socket.set_onmessage(None);
        self.socket.set_onclose(None);
        self.socket.set_onopen(None);
        self.socket.set_onerror(None);
        let _ = self.socket.close();
    }
}

/// A JavaScript exception as an error.
fn js(value: JsValue) -> anyhow::Error {
    anyhow!(
        "{}",
        value.as_string().unwrap_or_else(|| format!("{value:?}"))
    )
}
