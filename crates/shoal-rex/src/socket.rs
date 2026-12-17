use std::path::Path;

use tokio::net::UnixStream;
use tokio_tungstenite::{
    WebSocketStream, client_async,
    tungstenite::{client::IntoClientRequest as _, http::HeaderValue},
};

use crate::{Error, Result};

pub(crate) type Socket = WebSocketStream<UnixStream>;

/// Opens a WebSocket to `path` on the server's Unix socket, asking for `subprotocol`.
pub(crate) async fn open(socket: &Path, path: &str, subprotocol: &'static str) -> Result<Socket> {
    let stream = UnixStream::connect(socket)
        .await
        .map_err(|source| Error::Connect {
            socket: socket.to_owned(),
            source,
        })?;
    let mut request = format!("ws://localhost{path}").into_client_request()?;
    request.headers_mut().insert(
        "Sec-WebSocket-Protocol",
        HeaderValue::from_static(subprotocol),
    );
    let (socket, response) = client_async(request, stream).await?;
    let accepted = response.headers().get("Sec-WebSocket-Protocol");
    if accepted.and_then(|value| value.to_str().ok()) != Some(subprotocol) {
        return Err(Error::protocol(format!(
            "the server did not accept the {subprotocol} subprotocol"
        )));
    }
    Ok(socket)
}
