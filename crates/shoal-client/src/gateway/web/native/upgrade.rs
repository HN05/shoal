use anyhow::{Result, ensure};
use shoal_http::{Client, Method, Upgraded, header::*};
use tokio_tungstenite::tungstenite::handshake::{client::generate_key, derive_accept_key};

pub(super) async fn open(http: &Client, url: &str) -> Result<Upgraded> {
    let key = generate_key();
    let request = http
        .request(Method::GET, &url.replacen("ws", "http", 1))
        .header(CONNECTION, "Upgrade")
        .header(UPGRADE, "websocket")
        .header(SEC_WEBSOCKET_VERSION, "13")
        .header(SEC_WEBSOCKET_KEY, &key)
        .build()?;
    let response = http.send(request).await?;
    ensure!(
        response.status().as_u16() == 101,
        "gateway refused the WebSocket upgrade with {}",
        response.status()
    );
    verify(response.headers(), &key)?;
    Ok(response.upgrade().await?)
}

fn verify(headers: &HeaderMap, key: &str) -> Result<()> {
    let connection = headers
        .get_all(CONNECTION)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .any(|token| token.trim().eq_ignore_ascii_case("upgrade"));
    ensure!(
        connection
            && headers
                .get(UPGRADE)
                .is_some_and(|value| value.as_bytes().eq_ignore_ascii_case(b"websocket")),
        "gateway did not upgrade to WebSocket"
    );
    let accept = derive_accept_key(key.as_bytes());
    let mut answers = headers.get_all(SEC_WEBSOCKET_ACCEPT).iter();
    ensure!(
        answers.next().is_some_and(|answer| answer == &accept) && answers.next().is_none(),
        "gateway sent an invalid WebSocket accept key"
    );
    ensure!(
        !headers.contains_key(SEC_WEBSOCKET_PROTOCOL)
            && !headers.contains_key(SEC_WEBSOCKET_EXTENSIONS),
        "gateway selected an unsolicited WebSocket protocol or extension"
    );
    Ok(())
}

#[cfg(test)]
mod tests;
