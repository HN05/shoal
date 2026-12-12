use anyhow::{Context as _, Result};
use futures_util::{SinkExt as _, StreamExt as _, future};
use shoal_protocol::protocol::MAX_FRAME;
use tokio_tungstenite::{
    Connector,
    tungstenite::{Message, protocol::WebSocketConfig},
};

use crate::gateway::relay::{Sent, Socket};

/// How an app reaches a gateway: its HTTP client for the token endpoint,
/// and WebSockets for the relay.
#[derive(Clone)]
pub struct Web {
    http: shoal_http::Client,
}

impl Web {
    pub fn new(http: shoal_http::Client) -> Self {
        Self { http }
    }

    /// The status and body of the answer to posting `form` to `url`.
    pub(super) async fn post_form(&self, url: &str, form: String) -> Result<(u16, Vec<u8>)> {
        let request = (self.http.request(shoal_http::Method::POST, url))
            .header(
                shoal_http::header::CONTENT_TYPE,
                "application/x-www-form-urlencoded",
            )
            .body(form)
            .build()
            .context("build the token request")?;
        let response = self.http.send(request).await?;
        let status = response.status().as_u16();
        let body = shoal_http::read_body(response, MOST_ANSWER_BYTES).await?;
        Ok((status, body))
    }

    /// A WebSocket to the relay at `url`.
    pub(crate) async fn socket(&self, url: &str) -> Result<impl Socket + Send + use<>> {
        let tls = Connector::Rustls(shoal_http::websocket_tls()?);
        let limits = WebSocketConfig::default()
            .max_message_size(Some(MAX_FRAME))
            .max_frame_size(Some(MAX_FRAME));
        let connected =
            tokio_tungstenite::connect_async_tls_with_config(url, Some(limits), false, Some(tls));
        let (socket, _) = connected
            .await
            .with_context(|| format!("could not reach the gateway's relay at {url}"))?;
        let socket = socket.sink_map_err(anyhow::Error::from).with(|sent| {
            future::ready(Ok::<_, anyhow::Error>(match sent {
                Sent::Token(token) => Message::text(token.expose()),
                Sent::Bytes(bytes) => Message::binary(bytes),
            }))
        });
        Ok(socket.filter_map(|message| {
            future::ready(match message {
                Ok(Message::Binary(bytes)) => Some(Ok(bytes.to_vec())),
                Ok(_) => None,
                Err(error) => Some(Err(error.into())),
            })
        }))
    }
}

/// The most bytes of the token endpoint's answer the app reads.
const MOST_ANSWER_BYTES: usize = 64 * 1024;
