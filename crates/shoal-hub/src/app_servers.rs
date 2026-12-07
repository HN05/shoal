//! The hub's forwarding of signed HTTP requests to the local servers
//! `[machine.hub] forward` names.
use std::{net::SocketAddr, sync::Arc, time::Duration};

use anyhow::{Context as _, Result, anyhow, ensure};
use http_body_util::{BodyExt as _, Full, combinators::BoxBody};
use hyper::{
    Request, Response, StatusCode, Uri, Version,
    body::{Bytes, Incoming},
    header::{self, HeaderMap, HeaderValue},
};
use hyper_util::rt::TokioIo;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::member_ids::MemberId;
use shoal_protocol::hub::{Nonce, Signature, app_servers};
use shoal_store::{Key, Write};
use tokio::sync::OwnedSemaphorePermit;

use super::{identity::verify, members};
use crate::{Hub, log, time::UnixTime};

shoal_store::stored_record! {
    /// The nonce of a forwarded request the hub took, which no later
    /// request may take again.
    pub(crate) NonceKind(TakenNonce) kind hub_forward_nonces {
        fn key(taken: &TakenNonce) -> Key {
            Key::new(taken.nonce.as_str())
        }
    }
    schema = crate::SCHEMA;
    writer = NonceWriter;
    samples = tests::nonces();
}

/// A nonce a request took, until no request signed with it is taken.
#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct TakenNonce {
    nonce: String,
    expires_at: UnixTime,
}

/// The body of a response the listener sends.
pub(super) type Body = BoxBody<Bytes, hyper::Error>;

impl Hub {
    /// The response to `request` from the server at `address`, once its
    /// member proves it signed it; the listener's `permit` for its
    /// connection stays held while an upgrade of it goes on.
    pub(super) async fn forward_to_server(
        &self,
        mut request: Request<Incoming>,
        address: SocketAddr,
        permit: Arc<OwnedSemaphorePermit>,
    ) -> Response<Body> {
        if let Err(error) = self.prove_member(&request).await {
            log!(
                "hub: refused a request to forward: {}",
                super::shown(&format!("{error:#}"))
            );
            return text(
                StatusCode::UNAUTHORIZED,
                "a paired member signs every request here",
            );
        }
        let headers = request.headers_mut();
        for name in [
            app_servers::TIME,
            app_servers::NONCE,
            app_servers::SIGNATURE,
        ] {
            headers.remove(name);
        }
        match forward(request, address, permit).await {
            Ok(response) => response,
            Err(error) => {
                log!("hub: could not forward a request to {address}: {error:#}");
                text(
                    StatusCode::BAD_GATEWAY,
                    "the server behind the hub did not answer",
                )
            }
        }
    }

    /// Check that a paired member the hub has not revoked signed
    /// `request` lately, and with a nonce no request took before.
    async fn prove_member(&self, request: &Request<Incoming>) -> Result<()> {
        let claim = Claim::of(request.headers())?;
        let now = crate::time::UnixTime::now().seconds();
        ensure!(
            now.unsigned_abs().abs_diff(claim.time) <= app_servers::SKEW.as_secs(),
            "it was signed at {}, too far from now",
            claim.time
        );
        let own = self.hub_identity().await?.public.clone();
        let member = claim.member.clone();
        let recorded = (self.store)
            .read(move |tx| members::find(tx, &member, &own))
            .await?;
        let key = match recorded {
            Some(recorded) if recorded.revoked_at.is_none() => recorded.key,
            _ => return Err(anyhow!("no paired member {}", claim.member)),
        };
        let target = request
            .uri()
            .path_and_query()
            .map_or("/", |target| target.as_str());
        let signed = app_servers::signed(
            &claim.member,
            claim.time,
            &claim.nonce,
            request.method().as_str(),
            target,
        );
        ensure!(
            verify(&key, &signed, &claim.signature),
            "its signature does not check"
        );
        let (nonce, expires_at) = (claim.nonce, claim.time + app_servers::SKEW.as_secs());
        let taken = (self.store).write(move |tx| take_nonce(tx, &nonce, expires_at));
        ensure!(taken.await?, "its nonce was used before");
        Ok(())
    }
}

/// Take `nonce`, unless a request took it before, keeping it until
/// `expires_at`, when no request signed with it is taken any longer.
fn take_nonce(tx: &Write<'_>, nonce: &Nonce, expires_at: u64) -> Result<bool> {
    let now = UnixTime::now();
    let writer = NonceWriter::new();
    let state = tx.state();
    for expired in (state.all::<NonceKind>()).filter(|taken| taken.expires_at < now) {
        tx.remove(&writer, &Key::new(expired.nonce.as_str()));
    }
    let nonce = nonce.to_string();
    if state.get::<NonceKind>(&Key::new(nonce.as_str())).is_some() {
        return Ok(false);
    }
    let expires_at = UnixTime::from_seconds(expires_at as i64);
    tx.put(&writer, TakenNonce { nonce, expires_at });
    Ok(true)
}

/// What a request's headers claim of who signed it.
struct Claim {
    member: MemberId,
    time: u64,
    nonce: Nonce,
    signature: Signature,
}

impl Claim {
    fn of(headers: &HeaderMap) -> Result<Self> {
        // One value each, so the member the server reads is the one the
        // signature proves, whichever of several it would take.
        let header = |name: &str| -> Result<&str> {
            let mut values = headers.get_all(name).iter();
            let value = values.next().with_context(|| format!("no {name} header"))?;
            ensure!(values.next().is_none(), "more than one {name} header");
            value
                .to_str()
                .with_context(|| format!("an unreadable {name} header"))
        };
        Ok(Self {
            member: MemberId::from(header(app_servers::MEMBER)?.to_owned()),
            time: header(app_servers::TIME)?
                .parse()
                .context("an unreadable time")?,
            nonce: header(app_servers::NONCE)?.parse()?,
            signature: header(app_servers::SIGNATURE)?.parse()?,
        })
    }
}

/// How long the server at an address has to accept a connection.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// The server at `address`'s response to `request`, on a connection of
/// its own, joining the two connections, holding `permit`, once both sides
/// upgrade it.
async fn forward(
    mut request: Request<Incoming>,
    address: SocketAddr,
    permit: Arc<OwnedSemaphorePermit>,
) -> Result<Response<Body>> {
    as_http1(&mut request)?;
    let stream = tokio::time::timeout(CONNECT_TIMEOUT, tokio::net::TcpStream::connect(address))
        .await
        .context("it did not accept the connection in time")??;
    let (mut sender, connection) =
        hyper::client::conn::http1::handshake(TokioIo::new(stream)).await?;
    tokio::spawn(async move {
        if let Err(error) = connection.with_upgrades().await {
            log!("hub: a forwarded connection ended: {error}");
        }
    });
    let upgrading = (request.headers().contains_key(hyper::header::UPGRADE))
        .then(|| hyper::upgrade::on(&mut request));
    let mut response = sender.send_request(request).await?;
    if let (Some(upgrading), StatusCode::SWITCHING_PROTOCOLS) = (upgrading, response.status()) {
        let upgraded = hyper::upgrade::on(&mut response);
        tokio::spawn(join_upgrade(upgrading, upgraded, permit));
    }
    Ok(response.map(|body| body.boxed()))
}

/// Give `request`, which may have come over HTTP/2, the shape of an
/// HTTP/1.1 request: HTTP/2 carries its host in the target, which an
/// HTTP/1.1 server reads in the `Host` header, and frames its body itself.
fn as_http1<B: hyper::body::Body>(request: &mut Request<B>) -> Result<()> {
    if request.version() != Version::HTTP_2 {
        return Ok(());
    }
    *request.version_mut() = Version::HTTP_11;
    // The authority replaces any Host the client sent (RFC 9113, section
    // 8.3.1), so the server routes by what the hub read.
    if let Some(authority) = request.uri().authority() {
        let host = HeaderValue::from_str(authority.as_str())?;
        request.headers_mut().insert(header::HOST, host);
    }
    join_cookies(request.headers_mut())?;
    frame_body(request);
    let target = request.uri().path_and_query().cloned();
    *request.uri_mut() = target.map_or_else(|| Uri::from_static("/"), Uri::from);
    Ok(())
}

/// Join the `Cookie` fields of `headers` into one, as HTTP/2 may split them
/// and an HTTP/1.1 server reads one (RFC 9113, section 8.2.3).
fn join_cookies(headers: &mut HeaderMap) -> Result<()> {
    let header::Entry::Occupied(cookies) = headers.entry(header::COOKIE) else {
        return Ok(());
    };
    let (_, values) = cookies.remove_entry_mult();
    let values = values.collect::<Vec<_>>();
    let joined = (values.iter().map(HeaderValue::as_bytes))
        .collect::<Vec<_>>()
        .join(&b"; "[..]);
    headers.insert(header::COOKIE, HeaderValue::from_bytes(&joined)?);
    Ok(())
}

/// Send `request`'s body chunked when it may hold data and only chunks
/// carry it whole: hyper's HTTP/1.1 client sends a GET's body of unknown
/// length as empty, and the trailers that `Trailer` names only after the
/// last chunk.
fn frame_body<B: hyper::body::Body>(request: &mut Request<B>) {
    let body = request.body();
    let known = body.size_hint().exact().is_some();
    let trailers = request.headers().contains_key(header::TRAILER);
    if body.is_end_stream() || (known && !trailers) {
        return;
    }
    let chunked = HeaderValue::from_static("chunked");
    request
        .headers_mut()
        .insert(header::TRANSFER_ENCODING, chunked);
}

/// Carry bytes both ways between the client's and the server's upgraded
/// connections until either ends, holding the client connection's
/// `permit` until then.
async fn join_upgrade(
    client: hyper::upgrade::OnUpgrade,
    server: hyper::upgrade::OnUpgrade,
    permit: Arc<OwnedSemaphorePermit>,
) {
    let joined = async {
        let (client, server) = tokio::try_join!(client, server)?;
        let (mut client, mut server) = (TokioIo::new(client), TokioIo::new(server));
        tokio::io::copy_bidirectional(&mut client, &mut server).await?;
        anyhow::Ok(())
    };
    if let Err(error) = joined.await {
        log!("hub: a forwarded upgrade ended: {error:#}");
    }
    drop(permit);
}

/// A response with `status` and `message` as its text.
pub(super) fn text(status: StatusCode, message: &str) -> Response<Body> {
    let body = Full::new(Bytes::from(format!("{message}\n")));
    let mut response = Response::new(body.map_err(|never| match never {}).boxed());
    *response.status_mut() = status;
    response
}

#[cfg(test)]
mod tests;
